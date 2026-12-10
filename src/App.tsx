import { motion, AnimatePresence, useAnimation } from "framer-motion";
import { useEffect, useLayoutEffect, useState, useCallback, useMemo, useRef, memo } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { getVersion } from "@tauri-apps/api/app";
import { useI18n } from "./i18n";
import type { UpdateCheckResult } from "./updater";
import { batteryTooltip, type BatteryDetails } from "./batteryTooltip";
import {
	createRegionSender,
	measureElements,
	notchPillBox,
	onPixelRatioChange,
	type NotchPosition,
	type RegionRect
} from "./windowRegion";
import { currentNotchScreenFactor } from "./notchScale";
import "./App.css";
import { initTheme } from "./theme";
import {
	PlayIcon,
	PauseIcon,
	SkipBackIcon,
	SkipForwardIcon,
	VolumeLowIcon,
	VolumeHighIcon,
	MusicNoteIcon,
	HeadphonesIcon
} from "./icons";
import { CompactMediaPlayer } from "./CompactMediaPlayer";
import { useWeather } from "./hooks/useWeather";
import { useSettingsSync } from "./hooks/useSettingsSync";
import {
	settingsStore,
	subscribeTauriSettingsSync,
	useSetting
} from "./settings/settingsStore";
import { NotchNavBar, type NotchNavItem, type NotchNavTabId } from "./notch/components/NotchNavBar";
import { NotchFixedWings } from "./notch/components/NotchFixedWings";
import { useTrailingThrottle } from "./hooks/useTrailingThrottle";
import { useVoiceNotch } from "./hooks/useVoiceNotch";
import { reloadIfMirrorWasStale } from "./hooks/settingsMirror";
import { NotchNotificationBanner } from "./notch/components/NotchNotificationBanner";
import {
	ContextClipboardPulseBar,
	ContextMeetingBar,
	type ClipboardPulseEvent,
	type MeetingContextState
} from "./notch/components/ContextNotchBars";
import { useWindowsNotifications } from "./notch/hooks/useWindowsNotifications";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { startDrag } from "@crabnebula/tauri-plugin-drag";
import type { WidgetConfig } from "./components/StatusWidgetConfig";
import { EdgeSurface } from "./components/EdgeSurface";
import { ShelfTypeIcon } from "./components/ShelfTypeIcon";
import { WifiPanel } from "./components/WifiPanel";
import { BluetoothPanel } from "./components/BluetoothPanel";
import { PrayerTimesPanel } from "./components/PrayerTimesPanel";
import { TasksNotchPanel } from "./components/TasksNotchPanel";
import { AiChatNotchPanel } from "./components/AiChatNotchPanel";
import { AutomationsNotchPanel } from "./components/AutomationsNotchPanel";
import { ClipboardNotchPanel } from "./components/ClipboardNotchPanel";
import { VoiceNotchBar } from "./components/VoiceNotchBar";
import { AthanNotchBanner } from "./components/AthanNotchBanner";
import type { TasksNotchConfig, TasksSubTab } from "./types/tasks";
import type { AiChatNotchConfig, AiChatProviderChoice } from "./types/aiChat";
import { NotificationPanel } from "./components/NotificationPanel";
import { usePrayerTimes, formatPrayerTime } from "./hooks/usePrayerTimes";
import { qrToSvgPaths } from "./utils/qrCode";
import {
	Cpu,
	MemoryStick,
	HardDrive,
	ArrowUpDown,
	BellRing,
	Play,
	Pause,
	RotateCcw,
	Type,
	X,
	QrCode,
	Wifi,
	Globe,
	Check,
	CheckCircle2,
	AlertCircle,
	FolderOpen,
	Copy,
	ChevronLeft,
	ChevronRight,
	Inbox,
	Music
} from "lucide-react";

/**
 * The notch has two kinds of content:
 * - Panels are tools the user chooses. A click opens the last-used panel by
 *   default, or a selected fixed panel when panel memory is turned off.
 * - Live activities (music, a set timer, a filled shelf) show a compact form in
 *   the pill or a bubble beside it, and opening one shows its own view, which
 *   stands alone (no panel arrows) and is never remembered as the last panel.
 *   Dragging files onto the notch also opens the shelf. Wheel/swipe switches
 *   between tool panels, including when a live activity occupies the pill.
 */
type NotchPanel = "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat" | "automations" | "clipboard";
const NOTCH_PANELS: readonly NotchPanel[] = [
	"command-center",
	"calendar",
	"prayer",
	"tasks",
	"ai-chat",
	"automations",
	"clipboard"
];
const asNotchPanel = (value: unknown): NotchPanel | null =>
	NOTCH_PANELS.includes(value as NotchPanel) ? (value as NotchPanel) : null;

// Pomodoro timer limit.
const MAX_TIMER_SECONDS = 180 * 60;
/** Gap (CSS px) between the top screen edge and a floating notch. */
const NOTCH_FLOAT_GAP = 8;

// Inline timer editing: digits fill from the right and the colon is inserted
// automatically ("130" -> 1:30, "2500" -> 25:00, "45" -> 0:45).
const timerDigitsToSeconds = (digits: string): number | null => {
	if (!digits) return null;
	const secs = parseInt(digits.slice(-2) || "0", 10);
	const mins = parseInt(digits.slice(0, -2) || "0", 10);
	const total = mins * 60 + secs;
	return total > 0 && total <= MAX_TIMER_SECONDS ? total : null;
};

const timerSecondsToDigits = (seconds: number): string => {
	const mins = Math.floor(seconds / 60);
	const secs = seconds % 60;
	return `${mins}${secs.toString().padStart(2, "0")}`.replace(/^0+(?=\d)/, "");
};

const formatTimerDigits = (digits: string): string => {
	if (!digits) return "0:00";
	const secs = digits.slice(-2).padStart(2, "0");
	const mins = parseInt(digits.slice(0, -2) || "0", 10);
	return `${mins}:${secs}`;
};

// Completion chime for the Pomodoro timer. Synthesized with the Web Audio API
// so no audio asset is needed; created on the Start click so the webview's
// autoplay policy lets it play when the timer ends.
let timerChimeCtx: AudioContext | null = null;

const getTimerChimeCtx = (): AudioContext | null => {
	try {
		if (!timerChimeCtx) timerChimeCtx = new AudioContext();
		if (timerChimeCtx.state === "suspended") timerChimeCtx.resume().catch(() => {});
		return timerChimeCtx;
	} catch {
		return null;
	}
};

const playTimerChime = () => {
	const ctx = getTimerChimeCtx();
	if (!ctx) return;
	const start = ctx.currentTime + 0.02;
	const master = ctx.createGain();
	master.gain.value = 0.45;
	master.connect(ctx.destination);

	// Soft rising bell arpeggio (A5–C#6–E6) with a quiet octave harmonic.
	const notes = [
		{ freq: 880.0, at: 0 },
		{ freq: 1108.73, at: 0.18 },
		{ freq: 1318.51, at: 0.36 }
	];
	notes.forEach(({ freq, at }) => {
		const osc = ctx.createOscillator();
		const harmonic = ctx.createOscillator();
		const gain = ctx.createGain();
		const harmonicGain = ctx.createGain();
		osc.type = "sine";
		osc.frequency.value = freq;
		harmonic.type = "sine";
		harmonic.frequency.value = freq * 2.01;
		harmonicGain.gain.value = 0.12;
		gain.gain.setValueAtTime(0.0001, start + at);
		gain.gain.exponentialRampToValueAtTime(0.32, start + at + 0.02);
		gain.gain.exponentialRampToValueAtTime(0.0001, start + at + 1.4);
		osc.connect(gain);
		harmonic.connect(harmonicGain);
		harmonicGain.connect(gain);
		gain.connect(master);
		osc.start(start + at);
		harmonic.start(start + at);
		osc.stop(start + at + 1.5);
		harmonic.stop(start + at + 1.5);
	});
};

// Simple SVG icons
function WifiIcon({ enabled, connected }: { enabled: boolean; connected: boolean }) {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
			opacity={!enabled ? 0.4 : connected ? 1 : 0.7}
		>
			<path d="M5 12.55a11 11 0 0 1 14.08 0" />
			<path d="M1.42 9a16 16 0 0 1 21.16 0" />
			<path d="M8.53 16.11a6 6 0 0 1 6.95 0" />
			<line x1="12" y1="20" x2="12.01" y2="20" />
		</svg>
	);
}

function TrayIcon() {
	return (
		<svg
			width="14"
			height="14"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<rect x="3" y="3" width="6" height="6" rx="1" />
			<rect x="15" y="3" width="6" height="6" rx="1" />
			<rect x="15" y="15" width="6" height="6" rx="1" />
			<rect x="3" y="15" width="6" height="6" rx="1" />
		</svg>
	);
}

function BatteryIcon({
	charging,
	level,
	threshold = 20
}: {
	charging: boolean;
	level: number;
	threshold?: number;
}) {
	const percentage = Math.min(Math.max(level, 0), 100);

	return (
		<div
			style={{
				display: "flex",
				alignItems: "center",
				position: "relative",
				height: "14px",
				justifyContent: "center"
			}}
		>
			<svg width="20" height="10" viewBox="0 0 20 10" fill="none">
				{/* Battery Shell - Centered at 9px within 20px width, ignoring the tip's offset */}
				<rect
					x="2"
					y="0.75"
					width="14"
					height="8.5"
					rx="2.4"
					stroke="currentColor"
					strokeOpacity={0.35}
					strokeWidth="1.1"
				/>
				{/* Battery Tip */}
				<path
					d="M17.5 3.5V6.5"
					stroke="currentColor"
					strokeOpacity={0.35}
					strokeWidth="1.2"
					strokeLinecap="round"
				/>
				{/* Fill */}
				<rect
					x="3.8"
					y="2.5"
					width={Math.max(0.5, (percentage / 100) * 10.4)}
					height="5"
					rx="1"
					fill={charging ? "#32D74B" : percentage <= threshold ? "#FF453A" : "white"}
				/>
			</svg>
			{/* Charging Bolt - Centered on the battery body */}
			{charging && (
				<div
					style={{
						position: "absolute",
						top: "50%",
						left: "9px",
						transform: "translate(-50%, -50%)",
						color: "white",
						filter: "drop-shadow(0px 0px 1.5px rgba(0,0,0,0.8))"
					}}
				>
					<svg width="7" height="10" viewBox="0 0 8 12" fill="currentColor">
						<path d="M4.5 0L0 7H3.5L2.5 12L8 5H4.5L5.5 0H4.5Z" />
					</svg>
				</div>
			)}
		</div>
	);
}

function GreenDownArrowIcon() {
	return (
		<div
			style={{
				display: "inline-flex",
				alignItems: "center",
				justifyContent: "center",
				width: "18px",
				height: "18px",
				borderRadius: "50%",
				background: "rgba(50, 215, 75, 0.15)",
				border: "1px solid rgba(50, 215, 75, 0.35)",
				boxShadow: "0 0 8px rgba(50, 215, 75, 0.25)",
				flexShrink: 0,
				verticalAlign: "middle"
			}}
		>
			<svg
				width="10"
				height="10"
				viewBox="0 0 24 24"
				fill="none"
				stroke="#32D74B"
				strokeWidth="3"
				strokeLinecap="round"
				strokeLinejoin="round"
			>
				<line x1="12" y1="4" x2="12" y2="16"></line>
				<polyline points="18 10 12 16 6 10"></polyline>
				<line x1="6" y1="20" x2="18" y2="20"></line>
			</svg>
		</div>
	);
}

export const Visualizer = memo(function Visualizer({
	isPlaying,
	bars = 5,
	height = 20
}: {
	isPlaying: boolean;
	bars?: number;
	height?: number;
}) {
	const barRefs = useRef<(HTMLDivElement | null)[]>([]);

	useEffect(() => {
		if (!isPlaying) {
			for (let i = 0; i < bars; i++) {
				const el = barRefs.current[i];
				if (el) {
					el.style.transform = "scaleY(0.1)";
					el.style.opacity = "0.5";
				}
			}
			return;
		}

		const unlisten = listen<{ frequencies: number[] }>("audio-visualization", (event) => {
			const data = event.payload.frequencies;
			for (let i = 0; i < bars; i++) {
				const el = barRefs.current[i];
				if (el) {
					const val = data[i] ?? 0.18;
					el.style.transform = `scaleY(${Math.max(0.2, val)})`;
					el.style.opacity = "0.95";
				}
			}
		});

		return () => {
			unlisten.then((fn) => fn());
		};
	}, [isPlaying, bars]);

	return (
		<div
			className="visualizer-horizontal"
			style={{ height: `${height}px`, width: `${bars * 6}px` }}
		>
			{Array.from({ length: bars }).map((_, i) => (
				<div
					key={i}
					ref={(el) => {
						barRefs.current[i] = el;
					}}
					className="bar-horizontal"
					style={{
						transform: isPlaying ? "scaleY(0.2)" : "scaleY(0.1)",
						transformOrigin: "center",
						opacity: isPlaying ? 0.95 : 0.5,
						transition: "transform 0.08s ease-out, opacity 0.2s ease"
					}}
				/>
			))}
		</div>
	);
});

// Number of week rows the current month occupies. Calendar mode sizes the
// notch to the month so five-row months stay compact and six-row months never
// clip the last row.
const calendarMonthRows = (() => {
	const now = new Date();
	const firstWeekday = new Date(now.getFullYear(), now.getMonth(), 1).getDay();
	const daysInMonth = new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate();
	return Math.ceil((firstWeekday + daysInMonth) / 7);
})();

// Odometer-style digit for the timer clock. When the value changes the old
// digit rolls up and out while the new one rolls in from below with a slight
// 3D tilt — no card chrome, just the numerals.
const RollDigit = memo(function RollDigit({
	value,
	compact = false
}: {
	value: string;
	compact?: boolean;
}) {
	return (
		<span className={`roll-digit ${compact ? "compact" : ""}`}>
			<AnimatePresence initial={false}>
				<motion.span
					key={value}
					className="roll-num"
					initial={{ y: "72%", rotateX: -50, opacity: 0 }}
					animate={{ y: "0%", rotateX: 0, opacity: 1 }}
					exit={{ y: "-72%", rotateX: 50, opacity: 0 }}
					transition={{ duration: 0.4, ease: [0.22, 1, 0.36, 1] }}
				>
					{value}
				</motion.span>
			</AnimatePresence>
		</span>
	);
});

interface MediaInfo {
	title: string;
	artist: string;
	is_playing: boolean;
	has_media: boolean;
	artwork?: string[];
	position_ms?: number;
	duration_ms?: number;
	seek_enabled?: boolean;
	position_updated_at?: number;
}

interface WifiStatus {
	enabled: boolean;
	connected: boolean;
	ssid: string | null;
}

// A shelf file's preview from the backend: a picture when one can be made,
// else the opening text of a document or text file, and whether it's a folder
// (for the placeholder icon).
interface ShelfPreview {
	thumb: string | null;
	text: string | null;
	folder: boolean;
}

interface ShelfItem {
	id: string;
	type: "file" | "text";
	name: string;
	path?: string;
	text?: string;
	timestamp: number;
	source?: "local" | "lan-drop";
}

type NotchPanelMode =
	| "music"
	| "calendar"
	| "command-center"
	| "prayer"
	| "tasks"
	| "ai-chat"
	| "automations"
	| "clipboard"
	| "translator"
	| "converter"
	| "voice"
	| "status"
	| "shelf"
	| "wifi"
	| "bluetooth"
	| "notifications";

interface NotchTranslationState {
	id: number;
	status: "loading" | "result";
	title: string;
	text: string;
	error: boolean;
	fontSize: number;
	timeoutSec: number;
}

interface NotchConverterToastState {
	id: number;
	status: "completed" | "failed";
	targetFormat: string;
	targetLabel: string;
	inputs: string[];
	outputs: string[];
	error?: string;
}

function converterBaseName(rawPath: string): string {
	const trimmed = rawPath.trim().replace(/[\\/]+$/, "");
	if (!trimmed) return rawPath.trim();
	const parts = trimmed.split(/[\\/]/);
	return parts[parts.length - 1] || trimmed;
}

// The shelf is a short-lived stash: one row, newest first, oldest evicted.
const SHELF_MAX_ITEMS = 10;

const MARQUEE_SPEED = 30; // px/s — constant for all titles
const MARQUEE_MIN_DURATION = 5; // floor so short titles don't flicker

const TitleMarquee = ({ title }: { title: string }) => {
	const textRef = useRef<HTMLSpanElement>(null);
	const containerRef = useRef<HTMLDivElement>(null);
	const [isOverflowing, setIsOverflowing] = useState(false);
	const [scrollDistance, setScrollDistance] = useState(0);
	const [scrollDuration, setScrollDuration] = useState(8);

	useEffect(() => {
		const check = () => {
			if (textRef.current && containerRef.current) {
				const textWidth = textRef.current.scrollWidth;
				const containerWidth = containerRef.current.clientWidth;
				const overflow = textWidth > containerWidth;
				setIsOverflowing(overflow);
				if (overflow) {
					const distance = textWidth - containerWidth;
					setScrollDistance(distance);
					setScrollDuration(Math.max(distance / MARQUEE_SPEED, MARQUEE_MIN_DURATION));
				}
			}
		};
		check();
		const observer = new ResizeObserver(check);
		if (containerRef.current) observer.observe(containerRef.current);
		return () => observer.disconnect();
	}, [title]);

	return (
		<div
			ref={containerRef}
			className="premium-title-wrap"
			style={{ width: "100%", overflow: "hidden" }}
		>
			<span
				ref={textRef}
				className={`premium-title ${isOverflowing ? "marquee" : ""}`}
				style={
					{
						"--scroll-distance": isOverflowing ? `-${scrollDistance}px` : undefined,
						"--scroll-duration": `${scrollDuration}s`
					} as React.CSSProperties
				}
			>
				{title}
			</span>
		</div>
	);
};

function App() {
	const { t, lang, dir } = useI18n();
	const nu = t.notchUi;

	useEffect(() => {
		const unsubTheme = initTheme();
		const unsubStore = subscribeTauriSettingsSync();
		return () => {
			unsubTheme();
			unsubStore();
		};
	}, []);

	const [time, setTime] = useState("");
	const [isHovered, setIsHovered] = useState(false);
	// Expanded into a panel by a click. Hover alone only peeks.
	const [isOpen, setIsOpen] = useState(false);
	const isOpenRef = useRef(false);
	isOpenRef.current = isOpen;
	const [isReady, setIsReady] = useState(false);
	const [userScale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("zenith-scale") || "1.0")
	);
	// The notch grows and shrinks with its display on top of the user's
	// scale; the backend sizes the window with the same factor.
	const [screenFactor, setScreenFactor] = useState(currentNotchScreenFactor);
	useEffect(() => {
		const update = () => setScreenFactor(currentNotchScreenFactor());
		window.addEventListener("resize", update);
		const stopRatio = onPixelRatioChange(update);
		return () => {
			window.removeEventListener("resize", update);
			stopRatio();
		};
	}, []);
	const scale = userScale * screenFactor;
	const [timeFormat24h, setTimeFormat24h] = useState(
		() => localStorage.getItem("zenith-time-format-24h") === "true"
	);

	const [batteryLevel, setBatteryLevel] = useState(100);
	const [isCharging, setIsCharging] = useState(false);
	// Fetched when the pointer reaches the battery widget, for its tooltip.
	const [batteryDetails, setBatteryDetails] = useState<BatteryDetails | null>(null);
	// The status widget whose tooltip is open, the side of the pill it hangs
	// from, and the distance from the widget to just past that edge.
	const [statusTooltip, setStatusTooltip] = useState<{
		id: string;
		side: "below" | "left" | "right";
		offset: number;
	} | null>(null);
	const statusTooltipTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	// Width the hovered status strip needs so neither side runs into the clock.
	const [statusFitWidth, setStatusFitWidth] = useState(0);
	const [showPowerPulse, setShowPowerPulse] = useState(false);
	const [showLowBatteryPulse, setShowLowBatteryPulse] = useState(false);
	const [lowBatteryThreshold, setLowBatteryThreshold] = useState(() =>
		parseInt(localStorage.getItem("zenith-low-battery-threshold") || "20")
	);
	const prevChargingRef = useRef<boolean | null>(null);
	const powerPulseTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const lowBatteryPulseShownRef = useRef<boolean>(false);

	const [eventPeek, setEventPeek] = useState(false);
	const eventPeekTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const updatePulseTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const triggerEventPeek = useCallback((duration = 3000) => {
		setEventPeek(true);
		if (eventPeekTimeoutRef.current) clearTimeout(eventPeekTimeoutRef.current);
		eventPeekTimeoutRef.current = setTimeout(() => setEventPeek(false), duration);
	}, []);

	const [notchMode, setNotchMode] = useState(() => {
		const raw = localStorage.getItem("zenith-notch-mode") || "fixed";
		if (raw === "auto-hide") return "smart";
		return raw;
	});
	const [notchWorkDelay, setNotchWorkDelay] = useState(() => {
		const val = localStorage.getItem("zenith-notch-work-delay");
		if (val && val.trim().toLowerCase() === "never") return "never";
		const parsed = val !== null ? parseInt(val, 10) : 0;
		return Number.isFinite(parsed) ? String(Math.min(10000, Math.max(0, parsed))) : "0";
	});
	const [notchPosition, setNotchPosition] = useState<NotchPosition>(() => {
		const val = localStorage.getItem("zenith-notch-position");
		return val === "left" || val === "right" ? val : "center";
	});
	const notchWorkDelayRef = useRef(notchWorkDelay);
	notchWorkDelayRef.current = notchWorkDelay;
	const isOverlappedRef = useRef(false);
	const isWorkNeverOverlappedRef = useRef(false);

	useEffect(() => {
		if (isReady && prevChargingRef.current !== null && prevChargingRef.current !== isCharging) {
			const dur = notchMode === "work" ? 1000 : 4000;
			setShowPowerPulse(true);
			if (notchMode === "peek" || notchMode === "work") triggerEventPeek(dur);
			if (powerPulseTimeoutRef.current) clearTimeout(powerPulseTimeoutRef.current);
			powerPulseTimeoutRef.current = setTimeout(() => {
				setShowPowerPulse(false);
			}, dur);
		}
		prevChargingRef.current = isCharging;
	}, [isCharging, isReady, notchMode, triggerEventPeek]);

	useEffect(() => {
		// Trigger pulse when dropping below threshold while discharging
		if (
			isReady &&
			batteryLevel <= lowBatteryThreshold &&
			!isCharging &&
			!lowBatteryPulseShownRef.current
		) {
			const dur = notchMode === "work" ? 1000 : 5000;
			setShowLowBatteryPulse(true);
			if (notchMode === "peek" || notchMode === "work") triggerEventPeek(dur);
			lowBatteryPulseShownRef.current = true;
			setTimeout(() => setShowLowBatteryPulse(false), dur);
		}

		// Reset the "shown" state if battery is charged or threshold is lowered
		if (isCharging || batteryLevel > lowBatteryThreshold) {
			lowBatteryPulseShownRef.current = false;
		}
	}, [batteryLevel, isCharging, lowBatteryThreshold, isReady, notchMode, triggerEventPeek]);

	// Weather state (managed by useWeather hook)

	// Media state
	const [isPlaying, setIsPlaying] = useState(false);
	const [mediaInfo, setMediaInfo] = useState<MediaInfo>({
		title: "",
		artist: "",
		is_playing: false,
		has_media: false
	});
	const [albumArtUrl, setAlbumArtUrl] = useState<string | null>(null);
	const [albumArtKey, setAlbumArtKey] = useState(0);
	const [volume, setVolume] = useState(0.5);
	const [isMuted, setIsMuted] = useState(false);
	// Sliders show 0 while muted, matching the overlay HUD.
	const displayVolume = isMuted ? 0 : volume;
	// Null until the first successful fetch so the pill can't flash a wrong
	// default on startup.
	const [wifiStatus, setWifiStatus] = useState<WifiStatus | null>(null);
	const wifiEnabled = wifiStatus?.enabled ?? false;
	const wifiConnected = wifiStatus?.connected ?? false;
	const [bluetoothEnabled, setBluetoothEnabled] = useState(true);
	const [bluetoothBusy, setBluetoothBusy] = useState(false);
	const bluetoothTogglingRef = useRef(false);
	// Names of connected Bluetooth devices, for the controls tile.
	const [btConnectedNames, setBtConnectedNames] = useState<string[]>([]);
	const [batterySaverEnabled, setBatterySaverEnabled] = useState(false);
	const [currentBrightness, setCurrentBrightness] = useState(50);

	// System metrics for status widgets
	const [cpuUsage, setCpuUsage] = useState(0);
	const [ramUsage, setRamUsage] = useState(0);
	const [diskSpace, setDiskSpace] = useState(0);
	const [netUpSpeed, setNetUpSpeed] = useState(0);
	const [netDownSpeed, setNetDownSpeed] = useState(0);
	const [statusWidgets, setStatusWidgets] = useState<WidgetConfig>({
		left: ["weather"],
		right: ["battery"]
	});

	const [windowLabel, setWindowLabel] = useState<string>("");
	useEffect(() => {
		setWindowLabel(getCurrentWebviewWindow().label);
	}, []);

	// Only the main notch schedules alerts and plays the athan; the other notches follow it.
	const prayerTimes = usePrayerTimes({ owner: windowLabel === "main" });
	const showAthanBanner = prayerTimes.athanBannerVisible;

	// Update state
	const [updateAvailable, setUpdateAvailable] = useState(false);
	const [showUpdateIndicator, setShowUpdateIndicator] = useState(
		() => localStorage.getItem("zenith-show-update-indicator") !== "false"
	);
	const [showUpdatePulse, setShowUpdatePulse] = useState(false);

	useEffect(() => {
		if (windowLabel !== "main") return;

		let unlisten: (() => void) | undefined;
		let disposed = false;

		listen<UpdateCheckResult>("update-available", (event) => {
			setUpdateAvailable(event.payload.available);
			if (!event.payload.available) {
				setShowUpdatePulse(false);
				if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
				return;
			}
			const dur = notchMode === "work" ? 1000 : 6000;
			setShowUpdatePulse(true);
			if (notchMode === "peek" || notchMode === "work") triggerEventPeek(dur);
			if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
			updatePulseTimerRef.current = setTimeout(() => {
				setShowUpdatePulse(false);
			}, dur);
		}).then((fn) => {
			if (disposed) fn();
			else unlisten = fn;
		});

		invoke<UpdateCheckResult>("get_update_state")
			.then((state) => {
				// Only restore a badge; clearing is left to check results so a
				// late mount read cannot race an "update-available" event.
				if (state.available) setUpdateAvailable(true);
			})
			.catch((e) => console.error("Failed to read update state:", e));

		return () => {
			disposed = true;
			unlisten?.();
			if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
		};
	}, [windowLabel, notchMode, triggerEventPeek]);

	const [notchTranslation, setNotchTranslation] = useState<NotchTranslationState | null>(null);
	const [notchTranslationCopied, setNotchTranslationCopied] = useState(false);
	const [notchTranslationRemainingPct, setNotchTranslationRemainingPct] = useState(100);
	const notchTranslationOpen = notchTranslation !== null;
	const notchTranslationOpenRef = useRef(false);
	notchTranslationOpenRef.current = notchTranslationOpen;

	const [notchConverterToast, setNotchConverterToast] = useState<NotchConverterToastState | null>(null);
	const notchConverterOpen = notchConverterToast !== null;
	const notchConverterOpenRef = useRef(false);
	notchConverterOpenRef.current = notchConverterOpen;
	const seenConverterJobIdsRef = useRef<Set<string>>(new Set());

	const addShelfTextRef = useRef<(text: string) => void>(() => {});
	const { voiceState, setVoiceState, voiceLevel, voiceOpen, voiceOpenRef } = useVoiceNotch({
		windowLabel,
		getRestingMode: () => restingModeRef.current,
		addShelfTextRef,
		onExpand: () => setIsExpanded(true),
		onSetPanelMode: (updater) => setNotchPanelMode(updater)
	});

	const [isVisible, setIsVisible] = useState(true);
	const isVisibleRef = useRef(true);
	isVisibleRef.current = isVisible;
	const [isImpacted, setIsImpacted] = useState(false);
	const [isExpanded, setIsExpanded] = useState(false);
	const [startupAnimating, setStartupAnimating] = useState(false);

	const [dockMode, setDockMode] = useState(() => {
		const raw = localStorage.getItem("zenith-dock-mode") || "smart";
		if (raw === "auto-hide") return "smart";
		return raw;
	});
	const [notificationBannerOpen, setNotificationBannerOpen] = useState(false);
	const notificationBannerOpenRef = useRef(false);
	notificationBannerOpenRef.current = notificationBannerOpen;
	const [dockEnabled, setDockEnabled] = useState(
		() => localStorage.getItem("zenith-dock-enabled") === "true"
	);
	const [isNotchHovered, setIsNotchHovered] = useState(false);

	const [isEdgeHovered, setIsEdgeHovered] = useState(false);
	const isEdgeHoveredRef = useRef(false);
	isEdgeHoveredRef.current = isEdgeHovered;
	const [isOverlapped, setIsOverlapped] = useState(false);
	const [interactionState, setInteractionState] = useState<"active" | "grace" | "none">("none");
	const notchRef = useRef<HTMLDivElement>(null);
	// Measured to fit the hovered status strip; see statusFitWidth.
	const leftWidgetsRef = useRef<HTMLDivElement>(null);
	const rightWidgetsRef = useRef<HTMLDivElement>(null);
	const timeCenterRef = useRef<HTMLDivElement>(null);
	const musicBubbleRef = useRef<HTMLButtonElement>(null);
	const shelfBubbleRef = useRef<HTMLButtonElement>(null);
	const navRailRef = useRef<HTMLDivElement>(null);
	const notchEnabled = useSetting("zenith-notch-enabled");
	const notchEnabledRef = useRef(notchEnabled);
	notchEnabledRef.current = notchEnabled;
	const showFixedWingsRef = useRef(false);
	const [rightCcClosing, setRightCcClosing] = useState(false);
	const rightCcCloseTimerRef = useRef<number | null>(null);
	const startRightCcClose = () => {
		setRightCcClosing(true);
		if (rightCcCloseTimerRef.current) window.clearTimeout(rightCcCloseTimerRef.current);
		rightCcCloseTimerRef.current = window.setTimeout(() => {
			rightCcCloseTimerRef.current = null;
			setRightCcClosing(false);
		}, 240);
	};
	const notchFixedWings = useSetting("zenith-notch-fixed-wings");
	const notchWingActiveApp = useSetting("zenith-notch-wing-active-app");
	const notchWingWindowControls = useSetting("zenith-notch-wing-window-controls");
	const notchWingStatus = useSetting("zenith-notch-wing-status");
	const notchNavPosition = useSetting("zenith-notch-nav-position");
	const reportNotchRect = useRef<() => void>(() => {});
	const lastReportedNotchRectRef = useRef("");
	const targetBoxRef = useRef({ width: 34, height: 34, y: 250, visible: false });
	// The pill's target box in window CSS px, and the sender that applies the
	// notch window's region (holding earlier regions while it shrinks).
	const pillTargetRef = useRef<RegionRect | null>(null);
	const sendNotchRegion = useMemo(
		() =>
			createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			}),
		[]
	);

	// Recomputes the notch window's region from the pill's target box and the
	// floating parts drawn around it, and sends it if it changed. Reads only
	// refs and the DOM, so it is safe to call from any callback.
	const updateNotchRegion = () => {
		if (!notchEnabledRef.current) {
			sendNotchRegion(measureElements([[".screen-corner", 0]]));
			return;
		}
		const wanted: RegionRect[] = [];
		if (pillTargetRef.current) wanted.push(pillTargetRef.current);
		if (
			targetBoxRef.current.visible &&
			targetBoxRef.current.y >= 0 &&
			notchRef.current
		) {
			const r = notchRef.current.getBoundingClientRect();
			if (r.width > 0 && r.height > 0) {
				const pad = 24 * scale;
				wanted.push({
					x: r.left - pad,
					y: Math.max(0, r.top),
					width: r.width + pad * 2,
					height: r.height + pad
				});
			}
		}
		// Each floating part, padded to cover what it paints outside its box: a
		// tooltip card's shadow reaches 20px out plus a 6px drop, a bubble's
		// glow less, and the screen corners nothing.
		wanted.push(
			...measureElements([
				[".activity-bubble", 16],
				[".status-tooltip", 28],
				[".notch-nav-rail", 16],
				[".notch-fixed-topbar", 0],
				[".screen-corner", 0]
			])
		);
		sendNotchRegion(wanted);
	};
	const [systemSettingsReady, setSystemSettingsReady] = useState(false);
	const [waitForStartupSplash, setWaitForStartupSplash] = useState(false);
	const initialSystemSyncDone = useRef(false);
	const splashDone = useRef(false);
	const systemSyncQueue = useRef<Promise<void>>(Promise.resolve());
	const appliedDock = useRef<{ enabled: boolean; mode: string } | null>(null);
	const appliedNotchMode = useRef<string | null>(null);

	const NOTCH_EDGE_INSET = 24;
	isOverlappedRef.current = isOverlapped;
	const [clipboardPulseOpen, setClipboardPulseOpen] = useState(false);
	const isWorkNeverOverlapped =
		notchMode === "work" &&
		notchWorkDelay === "never" &&
		isOverlapped &&
		!notificationBannerOpen &&
		!clipboardPulseOpen &&
		!notchTranslationOpen &&
		!notchConverterOpen &&
		!showAthanBanner;
	isWorkNeverOverlappedRef.current = isWorkNeverOverlapped;
	const effectiveEdgeHovered = isEdgeHovered && !isWorkNeverOverlapped;
	const isAnyInteraction =
		isHovered ||
		isNotchHovered ||
		effectiveEdgeHovered ||
		eventPeek ||
		notchTranslationOpen ||
		notchConverterOpen ||
		notificationBannerOpen ||
		clipboardPulseOpen ||
		showPowerPulse ||
		showLowBatteryPulse ||
		showUpdatePulse ||
		voiceOpen;
	const isHidden =
		!startupAnimating &&
		!showAthanBanner &&
		!notchTranslationOpen &&
		!notchConverterOpen &&
		!notificationBannerOpen &&
		!clipboardPulseOpen &&
		!showPowerPulse &&
		!showLowBatteryPulse &&
		!showUpdatePulse &&
		!voiceOpen &&
		(notchMode === "smart" || notchMode === "work") &&
		isOverlapped &&
		interactionState === "none";

	useEffect(() => {
		if (isAnyInteraction) {
			setInteractionState("active");
		} else if (interactionState !== "none") {
			setInteractionState("grace");
			const timer = setTimeout(() => setInteractionState("none"), 800);
			return () => clearTimeout(timer);
		}
	}, [isAnyInteraction]);

	useEffect(() => {
		if (windowLabel) {
			invoke("set_notch_hovered", { hovered: isNotchHovered }).catch(() => {});
		}
	}, [isNotchHovered, windowLabel]);

	useEffect(() => {
		if (!notchEnabled) {
			setIsOpen(false);
			setIsHovered(false);
			setIsNotchHovered(false);
			setIsEdgeHovered(false);
		}
	}, [notchEnabled]);

	// Tell the backend whether the notch is actually on screen so a hidden
	// notch (smart/peek mode) stays click-through instead of swallowing clicks
	// in its footprint.
	useEffect(() => {
		if (windowLabel) {
			invoke("set_notch_visible", { visible: notchEnabled && isVisible && !isHidden }).catch(() => {});
		}
	}, [notchEnabled, isVisible, isHidden, windowLabel]);

	useEffect(() => {
		const updateRect = () => {
			if (notchRef.current && windowLabel) {
				// Activity bubbles sit beside the pill and must stay clickable too.
				const rects = [
					notchRef.current,
					musicBubbleRef.current,
					shelfBubbleRef.current,
					navRailRef.current
				]
					.filter((el): el is NonNullable<typeof el> => el !== null)
					.map((el) => el.getBoundingClientRect());
				let left = Math.min(...rects.map((r) => r.left));
				let top = Math.min(...rects.map((r) => r.top));
				let right = Math.max(...rects.map((r) => r.right));
				let bottom = Math.max(...rects.map((r) => r.bottom));

				// Include the target notch box while visible so backend hit-testing
				// covers the full expanding area immediately instead of closing mid-spring.
				const tb = targetBoxRef.current;
				if (tb.visible && tb.y >= 0) {
					const targetW = tb.width * scale;
					const targetH = tb.height * scale;
					const targetLeft =
						notchPosition === "left"
							? NOTCH_EDGE_INSET * scale
							: notchPosition === "right"
								? window.innerWidth - targetW - NOTCH_EDGE_INSET * scale
								: (window.innerWidth - targetW) / 2;
					const targetTop = tb.y * scale;
					left = Math.min(left, targetLeft);
					top = Math.min(Math.max(0, top), targetTop);
					right = Math.max(right, targetLeft + targetW);
					bottom = Math.max(bottom, targetTop + targetH);
				}

				if (showFixedWingsRef.current) {
					left = 0;
					top = 0;
					right = Math.max(right, window.innerWidth);
					bottom = Math.max(bottom, Math.round(36 * scale));
				}

				const payload = {
					x: Math.round(left),
					y: Math.round(top),
					width: Math.round(right - left),
					height: Math.round(bottom - top)
				};
				const key = `${payload.x},${payload.y},${payload.width},${payload.height}`;
				if (key !== lastReportedNotchRectRef.current) {
					lastReportedNotchRectRef.current = key;
					invoke("update_notch_rect", { rect: payload }).catch(() => {});
				}
				// Bubbles finishing their entrance land here too.
				updateNotchRegion();
			}
		};
		reportNotchRect.current = updateRect;

		updateRect();
		window.addEventListener("resize", updateRect);
		const observer = new ResizeObserver(updateRect);
		if (notchRef.current) observer.observe(notchRef.current);

		return () => {
			window.removeEventListener("resize", updateRect);
			observer.disconnect();
		};
	}, [isExpanded, isHidden, windowLabel, scale, notchPosition]);

	useEffect(() => {
		if (!windowLabel) return;

		// Only animate the main top-bar
		if (windowLabel !== "main") {
			setIsReady(true);
			setIsImpacted(true);
			setIsExpanded(true);
			invoke("setup_shelf_drop").catch(() => {});
			return;
		}

		const proceedWithStartup = () => {
			let marked = false;
			// Reveals the notch and tells Rust it may reserve the fixed-mode
			// strip. The strip is never reserved before this, so a notch that
			// cannot paint never leaves an empty gap at the top.
			const markReady = () => {
				if (marked) return;
				marked = true;
				setStartupAnimating(true);
				setIsReady(true);
				// WebView2 may only create its render child once shown, so
				// refresh the drop targets.
				invoke("setup_shelf_drop").catch(() => {});
				invoke("notch_frontend_ready").catch(() => {});
				setTimeout(() => {
					setIsImpacted(true);
					setIsExpanded(true);
				}, 240);
				setTimeout(() => setStartupAnimating(false), 4000);
			};
			const checkVisibility = async () => {
				try {
					const win = getCurrentWebviewWindow();
					if (await win.isVisible()) {
						markReady();
						return true;
					}
				} catch (e) {}
				return false;
			};

			let attempts = 0;
			const interval = setInterval(async () => {
				attempts++;
				if (await checkVisibility()) {
					clearInterval(interval);
				} else if (attempts > 20) {
					// The window is shown late on slow machines or when the
					// notch display was missing at launch. Never stay stuck
					// unready: showing the notch also shows the window.
					clearInterval(interval);
					markReady();
				}
			}, 200);

			checkVisibility();
			return interval;
		};

		// Mirror Overlay.tsx's splash decision so we only wait when a splash will actually fire.
		// Overlay always emits splash-done, but on a normal relaunch it emits it near-instantly
		// (after one async getVersion() call) — before this listener would be registered.
		// By making the same decision here we avoid a race and avoid any unnecessary delay.
		const firstRun = localStorage.getItem("zenith-first-run") === null;
		const storedVersion = localStorage.getItem("zenith-app-version");

		const waitForSplash = () => {
			// Splash is definitely coming — register listener now (2800ms animation gives us plenty of time)
			let started = false;
			let interval: ReturnType<typeof setInterval> | undefined;
			const unlistenSplash = listen("splash-done", () => {
				if (started) return;
				started = true;
				interval = proceedWithStartup();
				unlistenSplash.then((fn) => fn());
			});
			const safetyTimer = setTimeout(() => {
				if (started) return;
				started = true;
				interval = proceedWithStartup();
				unlistenSplash.then((fn) => fn());
			}, 6000);
			return () => {
				clearTimeout(safetyTimer);
				if (interval) clearInterval(interval);
				unlistenSplash.then((fn) => fn());
			};
		};

		if (firstRun || storedVersion === null) {
			// Splash is definitely showing — wait for it
			return waitForSplash();
		}

		// Has a version key — need async check to know if version changed
		let interval: ReturnType<typeof setInterval> | undefined;
		getVersion()
			.then((currentVersion) => {
				if (storedVersion !== currentVersion) {
					// Version changed — splash is coming, wait for it
					// (splash takes 2800ms so there's plenty of time to register the listener)
					waitForSplash();
				} else {
					// Same version — no splash, start immediately
					interval = proceedWithStartup();
				}
			})
			.catch(() => {
				interval = proceedWithStartup();
			});
		return () => {
			if (interval) clearInterval(interval);
		};
	}, [windowLabel]);

	// Settings state
	const [settingsWeatherEnabled, setSettingsWeatherEnabled] = useState(
		() => localStorage.getItem("zenith-weather-enabled") !== "false"
	);
	const [settingsCalendarEnabled, setSettingsCalendarEnabled] = useState(
		() => localStorage.getItem("zenith-calendar-enabled") !== "false"
	);
	const [settingsPrayerEnabled, setSettingsPrayerEnabled] = useState(
		() => localStorage.getItem("zenith-prayer-enabled") !== "false"
	);
	const [tasksConfig, setTasksConfig] = useState<TasksNotchConfig>(() => ({
		enabled: localStorage.getItem("zenith-tasks-enabled") !== "false",
		defaultTab:
			localStorage.getItem("zenith-tasks-default-tab") === "notes"
				? "notes"
				: localStorage.getItem("zenith-tasks-default-tab") === "remember"
					? "remember"
					: "tasks",
		lastTab: localStorage.getItem("zenith-tasks-last-tab") === "notes" ? "notes" : "tasks",
		showTasksTab: localStorage.getItem("zenith-tasks-show-tasks") !== "false",
		showNotesTab: localStorage.getItem("zenith-tasks-show-notes") !== "false",
		showCompleted: localStorage.getItem("zenith-tasks-show-completed") !== "false",
		showTaskNotes: localStorage.getItem("zenith-tasks-show-task-notes") !== "false",
		showSourceBadge: localStorage.getItem("zenith-tasks-show-source-badge") !== "false",
		showQuickAdd: localStorage.getItem("zenith-tasks-show-quick-add") !== "false",
		density: localStorage.getItem("zenith-tasks-density") === "compact" ? "compact" : "comfortable",
		defaultSource:
			localStorage.getItem("zenith-tasks-default-source") === "local" ||
			localStorage.getItem("zenith-tasks-default-source") === "google" ||
			localStorage.getItem("zenith-tasks-default-source") === "notion"
				? (localStorage.getItem("zenith-tasks-default-source") as "local" | "google" | "notion")
				: "auto",
		autoSync: localStorage.getItem("zenith-tasks-auto-sync") !== "false",
		syncIntervalSec: parseInt(localStorage.getItem("zenith-tasks-sync-interval") || "120", 10) || 120
	}));
	const [aiChatConfig, setAiChatConfig] = useState<AiChatNotchConfig>(() => {
		const rawProv = localStorage.getItem("zenith-ai-chat-provider");
		const defaultProvider: AiChatProviderChoice =
			rawProv === "gemini" ||
			rawProv === "groq" ||
			rawProv === "openai" ||
			rawProv === "custom" ||
			rawProv === "local"
				? rawProv
				: "inherit";
		const rawSharedProv = localStorage.getItem("zenith-translator-provider");
		const sharedProvider =
			rawSharedProv === "groq" || rawSharedProv === "openai" || rawSharedProv === "custom"
				? rawSharedProv
				: "gemini";
		return {
			enabled: localStorage.getItem("zenith-ai-chat-enabled") !== "false",
			defaultProvider,
			sharedEngine: localStorage.getItem("zenith-translator-engine") === "local" ? "local" : "cloud",
			sharedProvider
		};
	});
	const aiChatEnabledRef = useRef(aiChatConfig.enabled);
	aiChatEnabledRef.current = aiChatConfig.enabled;
	const [pendingAiDropPaths, setPendingAiDropPaths] = useState<string[]>([]);
	const consumePendingAiDrop = useCallback(() => setPendingAiDropPaths([]), []);
	const [pendingAiText, setPendingAiText] = useState<string | null>(null);
	const consumePendingAiText = useCallback(() => setPendingAiText(null), []);
	const [settingsClipboardEnabled, setSettingsClipboardEnabled] = useState(
		() => localStorage.getItem("zenith-clipboard-enabled") !== "false"
	);
	const [settingsAutomationsEnabled, setSettingsAutomationsEnabled] = useState(
		() => localStorage.getItem("zenith-automations-enabled") !== "false"
	);

	const [notificationsEnabled, setNotificationsEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-enabled") !== "false"
	);
	const [notificationsSilent, setNotificationsSilent] = useState(
		() => localStorage.getItem("zenith-notifications-silent") === "true"
	);
	const [notificationsNotchEnabled, setNotificationsNotchEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-notch-enabled") !== "false"
	);

	const toggleNotificationsSetting = () => {
		setNotificationsEnabled((prev) => {
			const next = !prev;
			localStorage.setItem("zenith-notifications-enabled", String(next));
			invoke("save_setting", { key: "zenith-notifications-enabled", value: String(next) }).catch(console.error);
			return next;
		});
	};

	const toggleNotificationsSilentSetting = () => {
		setNotificationsSilent((prev) => {
			const next = !prev;
			localStorage.setItem("zenith-notifications-silent", String(next));
			invoke("save_setting", { key: "zenith-notifications-silent", value: String(next) }).catch(console.error);
			return next;
		});
	};

	const toggleNotificationsNotchSetting = () => {
		setNotificationsNotchEnabled((prev) => {
			const next = !prev;
			localStorage.setItem("zenith-notifications-notch-enabled", String(next));
			invoke("save_setting", { key: "zenith-notifications-notch-enabled", value: String(next) }).catch(console.error);
			return next;
		});
	};

	const [settingsTimerSoundEnabled, setSettingsTimerSoundEnabled] = useState(
		() => localStorage.getItem("zenith-timer-sound-enabled") !== "false"
	);
	const [settingsMusicModeEnabled, setSettingsMusicModeEnabled] = useState(
		() => localStorage.getItem("zenith-music-mode-enabled") !== "false"
	);
	const [rememberPanelEnabled, setRememberPanelEnabled] = useState(
		() => (localStorage.getItem("zenith-notch-remember-panel") ??
			localStorage.getItem("zenith-notch-click-to-open")) !== "false"
	);
	const rememberPanelEnabledRef = useRef(rememberPanelEnabled);
	rememberPanelEnabledRef.current = rememberPanelEnabled;
	const [defaultPanel, setDefaultPanel] = useState<NotchPanel>(() =>
		asNotchPanel(localStorage.getItem("zenith-notch-default-panel")) ?? "calendar"
	);
	// The panel the open notch was last left on. Opening the notch returns to it,
	// across restarts too (zenith-notch-last-panel).
	const [lastPanel, setLastPanel] = useState<NotchPanel | null>(() =>
		asNotchPanel(localStorage.getItem("zenith-notch-last-panel"))
	);
	const lastPanelRef = useRef<NotchPanel | null>(lastPanel);
	lastPanelRef.current = lastPanel;
	const [settingsMusicCompactNotch, setSettingsMusicCompactNotch] = useState(
		() => localStorage.getItem("zenith-music-compact-notch") !== "false"
	);
	const [shelfPersist, setShelfPersist] = useState(
		() => localStorage.getItem("zenith-shelf-persist") === "true"
	);
	const [settingsVisualizerEnabled, setSettingsVisualizerEnabled] = useState(
		() => localStorage.getItem("zenith-visualizer-enabled") !== "false"
	);
	const [settingsAlbumArtEnabled, setSettingsAlbumArtEnabled] = useState(
		() => localStorage.getItem("zenith-media-album-art-enabled") !== "false"
	);
	const [settingsAmbienceEnabled, setSettingsAmbienceEnabled] = useState(
		() => localStorage.getItem("zenith-media-ambience-enabled") !== "false"
	);
	const [settingsCompactGlowEnabled, setSettingsCompactGlowEnabled] = useState(
		() => localStorage.getItem("zenith-media-compact-glow-enabled") !== "false"
	);
	const [settingsCornersEnabled, setSettingsCornersEnabled] = useState(
		() => localStorage.getItem("zenith-corners-enabled") === "true"
	);
	// Floating notch: an island detached from the top edge (like the
	// iPhone's Dynamic Island) instead of hanging from it with flares.
	const [notchFloating, setNotchFloating] = useState(
		() => localStorage.getItem("zenith-notch-floating") !== "false"
	);
	const [mediaLayout, setMediaLayout] = useState<"classic" | "compact">(
		() => (localStorage.getItem("zenith-media-layout") as "classic" | "compact") || "classic"
	);
	const [compactVolumeExpanded, setCompactVolumeExpanded] = useState(false);

	// Weather hook
	const {
		temperature,
		weatherCondition,
		weatherIcon: WeatherIcon,
		cityName,
		tempUnit
	} = useWeather(settingsWeatherEnabled);

	useEffect(() => {
		if (!windowLabel) return;
		let cancelled = false;

		invoke<Record<string, string>>("load_settings")
			.then(async (settings) => {
				if (await reloadIfMirrorWasStale(settings)) return;
		if (settings) settingsStore.hydrate(settings);
				if (cancelled) return;
				const getVal = (key: string, fallback: string | null = null) => {
					const altKey = key.startsWith("bloom-")
						? "zenith-" + key.slice("bloom-".length)
						: key.startsWith("zenith-")
						? "bloom-" + key.slice("zenith-".length)
						: key;
					const val = settings[key] ?? settings[altKey];
					if (val !== undefined && val !== null) return String(val);
					const local = localStorage.getItem(key) ?? localStorage.getItem(altKey);
					if (local !== null) return local;
					return fallback;
				};

				setSettingsWeatherEnabled(getVal("zenith-weather-enabled", "true") !== "false");
				setSettingsCalendarEnabled(getVal("zenith-calendar-enabled", "true") !== "false");
				setSettingsPrayerEnabled(getVal("zenith-prayer-enabled", "true") !== "false");
				setNotificationsEnabled(getVal("zenith-notifications-enabled", "true") !== "false");
				setNotificationsSilent(getVal("zenith-notifications-silent", "false") === "true");
				setNotificationsNotchEnabled(getVal("zenith-notifications-notch-enabled", "true") !== "false");
				setTasksConfig({
					enabled: getVal("zenith-tasks-enabled", "true") !== "false",
					defaultTab:
						getVal("zenith-tasks-default-tab", "tasks") === "notes"
							? "notes"
							: getVal("zenith-tasks-default-tab", "tasks") === "remember"
								? "remember"
								: "tasks",
					lastTab: getVal("zenith-tasks-last-tab", "tasks") === "notes" ? "notes" : "tasks",
					showTasksTab: getVal("zenith-tasks-show-tasks", "true") !== "false",
					showNotesTab: getVal("zenith-tasks-show-notes", "true") !== "false",
					showCompleted: getVal("zenith-tasks-show-completed", "true") !== "false",
					showTaskNotes: getVal("zenith-tasks-show-task-notes", "true") !== "false",
					showSourceBadge: getVal("zenith-tasks-show-source-badge", "true") !== "false",
					showQuickAdd: getVal("zenith-tasks-show-quick-add", "true") !== "false",
					density: getVal("zenith-tasks-density", "comfortable") === "compact" ? "compact" : "comfortable",
					defaultSource:
						getVal("zenith-tasks-default-source") === "local" ||
						getVal("zenith-tasks-default-source") === "google" ||
						getVal("zenith-tasks-default-source") === "notion"
							? (getVal("zenith-tasks-default-source") as "local" | "google" | "notion")
							: "auto",
					autoSync: getVal("zenith-tasks-auto-sync", "true") !== "false",
					syncIntervalSec: parseInt(getVal("zenith-tasks-sync-interval", "120") || "120", 10) || 120
				});
				setSettingsTimerSoundEnabled(getVal("zenith-timer-sound-enabled", "true") !== "false");
				setSettingsMusicModeEnabled(getVal("zenith-music-mode-enabled", "true") !== "false");
				setRememberPanelEnabled(
					(getVal("zenith-notch-remember-panel") ?? getVal("zenith-notch-click-to-open", "true")) !== "false"
				);
				setDefaultPanel(asNotchPanel(getVal("zenith-notch-default-panel")) ?? "calendar");
				setShelfPersist(getVal("zenith-shelf-persist", "false") === "true");
				setSettingsClipboardEnabled(getVal("zenith-clipboard-enabled", "true") !== "false");
				setSettingsAutomationsEnabled(getVal("zenith-automations-enabled", "true") !== "false");
				setSettingsMusicCompactNotch(getVal("zenith-music-compact-notch", "true") !== "false");
				setLastPanel(asNotchPanel(getVal("zenith-notch-last-panel")));
				setAiChatConfig({
					enabled: getVal("zenith-ai-chat-enabled", "true") !== "false",
					defaultProvider: (() => {
						const p = getVal("zenith-ai-chat-provider", "inherit");
						return p === "gemini" ||
							p === "groq" ||
							p === "openai" ||
							p === "custom" ||
							p === "local"
							? p
							: "inherit";
					})(),
					sharedEngine:
						getVal("zenith-translator-engine", "cloud") === "local" ? "local" : "cloud",
					sharedProvider: (() => {
						const p = getVal("zenith-translator-provider", "gemini");
						return p === "groq" || p === "openai" || p === "custom" ? p : "gemini";
					})()
				});
				const viz =
					getVal("zenith-media-visualizer-enabled") ?? getVal("zenith-visualizer-enabled", "true");
				setSettingsVisualizerEnabled(viz !== "false");
				setSettingsAlbumArtEnabled(getVal("zenith-media-album-art-enabled", "true") !== "false");
				setSettingsAmbienceEnabled(getVal("zenith-media-ambience-enabled", "true") !== "false");
				setSettingsCompactGlowEnabled(
					getVal("zenith-media-compact-glow-enabled", "true") !== "false"
				);
				setSettingsCornersEnabled(getVal("zenith-corners-enabled", "false") === "true");
				setNotchFloating(getVal("zenith-notch-floating", "true") !== "false");
				setMediaLayout(getVal("zenith-media-layout", "classic") === "compact" ? "compact" : "classic");
				setTimeFormat24h(getVal("zenith-time-format-24h") === "true");

				const thresholdStr = getVal("zenith-low-battery-threshold", "20");
				if (thresholdStr) setLowBatteryThreshold(parseInt(thresholdStr as string));

				const nMode = getVal("zenith-notch-mode", "fixed");
				if (nMode) {
					const mapped = nMode === "auto-hide" ? "smart" : nMode;
					setNotchMode(mapped);
				}

				const nWorkDelay = getVal("zenith-notch-work-delay", "0");
				if (nWorkDelay) {
					if (nWorkDelay.trim().toLowerCase() === "never") {
						setNotchWorkDelay("never");
					} else {
						const parsed = parseInt(nWorkDelay, 10);
						setNotchWorkDelay(
							Number.isFinite(parsed) ? String(Math.min(10000, Math.max(0, parsed))) : "0"
						);
					}
				}

				const nPos = getVal("zenith-notch-position", "center");
				setNotchPosition(nPos === "left" || nPos === "right" ? nPos : "center");

				if (windowLabel === "main") {
					const firstRun = localStorage.getItem("zenith-first-run") === null;
					if (firstRun) {
						if (!import.meta.env.DEV) {
							invoke<boolean>("get_autostart_enabled")
								.then((enabled) => {
									if (!enabled) {
										return invoke("set_autostart_enabled", { enabled: true });
									}
								})
								.catch(() => {});
						}
						localStorage.setItem("zenith-first-run", "done");
					}
					const rawDockMode = getVal("zenith-dock-mode", "smart") as string;
					const dockMode = rawDockMode === "auto-hide" ? "smart" : rawDockMode;
					setDockMode(dockMode);
					setDockEnabled(getVal("zenith-dock-enabled", "false") === "true");
					const storedVersion = localStorage.getItem("zenith-app-version");
					let waitForSplash = firstRun || storedVersion === null;
					if (!waitForSplash) {
						try {
							waitForSplash = storedVersion !== (await getVersion());
						} catch {
							// Version lookup is optional; continue startup without a splash.
						}
					}
					if (cancelled) return;
					setWaitForStartupSplash(waitForSplash);
					setSystemSettingsReady(true);
				}

				const scaleVal = getVal("zenith-scale");
				if (scaleVal !== null) setScale(parseFloat(scaleVal));

				const widgetsVal = getVal("zenith-status-widgets");
				if (widgetsVal) {
					try {
						const parsed = JSON.parse(widgetsVal);
						if (parsed && Array.isArray(parsed.left) && Array.isArray(parsed.right)) {
							setStatusWidgets(parsed);
						}
					} catch {}
				}
			})
			.catch((error) => {
				console.error(error);
				if (!cancelled && windowLabel === "main") setSystemSettingsReady(true);
			});
		return () => {
			cancelled = true;
		};
	}, [windowLabel]); // eslint-disable-line react-hooks/exhaustive-deps

	useEffect(() => {
		// Disable context menu globally
		const preventContext = (e: MouseEvent) => e.preventDefault();
		document.addEventListener("contextmenu", preventContext);

		const unlistenVisibility = listen<boolean>("visibility-change", (event) => {
			setIsVisible(event.payload);
		});

		const unlistenNotchOverlap = listen<boolean | { target?: string; overlapped: boolean }>(
			"notch-overlap",
			(event) => {
				const payload = event.payload;
				if (typeof payload === "object" && payload !== null) {
					if (payload.target && payload.target !== windowLabel) return;
					setIsOverlapped(Boolean(payload.overlapped));
				} else {
					setIsOverlapped(Boolean(payload));
				}
			}
		);

		const unlistenNotchEdgeHover = listen<boolean | { target?: string; hovered: boolean; in_top_span?: boolean }>("notch-edge-hover", (event) => {
			const payload = event.payload;
			if (typeof payload === "object" && payload !== null) {
				if (payload.target && payload.target !== windowLabel) {
					return;
				}
				if (payload.hovered && isWorkNeverOverlappedRef.current) {
					setIsEdgeHovered(false);
					return;
				}
				setIsEdgeHovered(payload.hovered);
				if (payload.hovered) {
					releaseDeferredRef.current = false;
				}
			} else {
				if (payload && isWorkNeverOverlappedRef.current) {
					setIsEdgeHovered(false);
					return;
				}
				setIsEdgeHovered(payload);
				if (payload) {
					releaseDeferredRef.current = false;
				}
			}
		});

		// The backend emits this when the window flips to click-through while
		// the webview still thinks the pointer is inside the notch (it cannot
		// receive the mouseleave once the window is click-through).
		const unlistenNotchPointerLeft = listen<{ target?: string } | null>("notch-pointer-left", (event) => {
			if (event?.payload && typeof event.payload === "object" && event.payload.target) {
				if (event.payload.target !== windowLabel) return;
			}
			releaseNotchHover();
		});

		return () => {
			unlistenVisibility.then((f) => f());
			unlistenNotchOverlap.then((f) => f());
			unlistenNotchEdgeHover.then((f) => f());
			unlistenNotchPointerLeft.then((f) => f());
			document.removeEventListener("contextmenu", preventContext);
		};
	}, [windowLabel]);

	// Settings sync — consolidated dispatch for all settings events
	useSettingsSync(
		{
			"zenith-weather-enabled": setSettingsWeatherEnabled,
			"zenith-calendar-enabled": setSettingsCalendarEnabled,
			"zenith-prayer-enabled": setSettingsPrayerEnabled,
			"zenith-notifications-enabled": (v: unknown) => setNotificationsEnabled(v !== false && v !== "false"),
			"zenith-notifications-silent": (v: unknown) => setNotificationsSilent(v === true || v === "true"),
			"zenith-notifications-notch-enabled": (v: unknown) => setNotificationsNotchEnabled(v !== false && v !== "false"),
			"zenith-timer-sound-enabled": setSettingsTimerSoundEnabled,
			"zenith-music-mode-enabled": setSettingsMusicModeEnabled,
			"zenith-notch-remember-panel": setRememberPanelEnabled,
			"zenith-notch-default-panel": (v: unknown) =>
				setDefaultPanel(asNotchPanel(v) ?? "calendar"),
			"zenith-shelf-persist": setShelfPersist,
			"zenith-music-compact-notch": setSettingsMusicCompactNotch,
			"zenith-notch-last-panel": (v: unknown) => setLastPanel(asNotchPanel(v)),
			"zenith-media-visualizer-enabled": setSettingsVisualizerEnabled,
			"zenith-visualizer-enabled": setSettingsVisualizerEnabled,
			"zenith-media-album-art-enabled": setSettingsAlbumArtEnabled,
			"zenith-media-ambience-enabled": setSettingsAmbienceEnabled,
			"zenith-media-compact-glow-enabled": setSettingsCompactGlowEnabled,
			"zenith-media-layout": setMediaLayout,
			"zenith-corners-enabled": setSettingsCornersEnabled,
			"zenith-notch-floating": setNotchFloating,
			"zenith-scale": setScale,
			"zenith-low-battery-threshold": setLowBatteryThreshold,
			"zenith-dock-enabled": setDockEnabled,
			"zenith-dock-mode": setDockMode,
			"zenith-notch-mode": setNotchMode,
			"zenith-notch-work-delay": (v: unknown) => {
				if (typeof v === "string" && v.trim().toLowerCase() === "never") {
					setNotchWorkDelay("never");
					return;
				}
				const parsed = typeof v === "number" ? v : parseInt(String(v), 10);
				setNotchWorkDelay(
					Number.isFinite(parsed) ? String(Math.min(10000, Math.max(0, Math.round(parsed)))) : "0"
				);
			},
			"zenith-notch-position": (v: unknown) =>
				setNotchPosition(v === "left" || v === "right" ? v : "center"),
			"zenith-status-widgets": (value) => {
				try {
					const parsed = JSON.parse(value);
					if (parsed && Array.isArray(parsed.left) && Array.isArray(parsed.right)) {
						setStatusWidgets(parsed);
					}
				} catch {}
			},
			"zenith-show-update-indicator": (value) => setShowUpdateIndicator(String(value) === "true"),
			"zenith-time-format-24h": setTimeFormat24h,
			"zenith-tasks-enabled": (v) => setTasksConfig((prev) => ({ ...prev, enabled: v !== false && v !== "false" })),
			"zenith-tasks-default-tab": (v) =>
				setTasksConfig((prev) => ({
					...prev,
					defaultTab: v === "notes" || v === "remember" ? v : "tasks"
				})),
			"zenith-tasks-last-tab": (v) =>
				setTasksConfig((prev) => ({
					...prev,
					lastTab: v === "notes" ? "notes" : "tasks"
				})),
			"zenith-tasks-show-tasks": (v) => setTasksConfig((prev) => ({ ...prev, showTasksTab: v !== false && v !== "false" })),
			"zenith-tasks-show-notes": (v) => setTasksConfig((prev) => ({ ...prev, showNotesTab: v !== false && v !== "false" })),
			"zenith-tasks-show-completed": (v) => setTasksConfig((prev) => ({ ...prev, showCompleted: v !== false && v !== "false" })),
			"zenith-tasks-show-task-notes": (v) => setTasksConfig((prev) => ({ ...prev, showTaskNotes: v !== false && v !== "false" })),
			"zenith-tasks-show-source-badge": (v) => setTasksConfig((prev) => ({ ...prev, showSourceBadge: v !== false && v !== "false" })),
			"zenith-tasks-show-quick-add": (v) => setTasksConfig((prev) => ({ ...prev, showQuickAdd: v !== false && v !== "false" })),
			"zenith-tasks-density": (v) =>
				setTasksConfig((prev) => ({
					...prev,
					density: v === "compact" ? "compact" : "comfortable"
				})),
			"zenith-tasks-default-source": (v) =>
				setTasksConfig((prev) => ({
					...prev,
					defaultSource: v === "local" || v === "google" || v === "notion" ? v : "auto"
				})),
			"zenith-tasks-auto-sync": (v) => setTasksConfig((prev) => ({ ...prev, autoSync: v !== false && v !== "false" })),
			"zenith-tasks-sync-interval": (v) =>
				setTasksConfig((prev) => ({ ...prev, syncIntervalSec: Number(v) || 120 })),
			"zenith-ai-chat-enabled": (v) =>
				setAiChatConfig((prev) => ({ ...prev, enabled: v !== false && v !== "false" })),
			"zenith-clipboard-enabled": (v) =>
				setSettingsClipboardEnabled(v !== false && v !== "false"),
			"zenith-automations-enabled": (v) =>
				setSettingsAutomationsEnabled(v !== false && v !== "false"),
			"zenith-ai-chat-provider": (v) =>
				setAiChatConfig((prev) => ({
					...prev,
					defaultProvider:
						v === "gemini" || v === "groq" || v === "openai" || v === "custom" || v === "local"
							? v
							: "inherit"
				})),
			"zenith-translator-engine": (v) =>
				setAiChatConfig((prev) => ({
					...prev,
					sharedEngine: v === "local" ? "local" : "cloud"
				})),
			"zenith-translator-provider": (v) =>
				setAiChatConfig((prev) => ({
					...prev,
					sharedProvider:
						v === "groq" || v === "openai" || v === "custom" ? v : "gemini"
				}))
		},
		[windowLabel]
	);

	// One owner applies the latest window settings. Superseded splash timers and
	// retries are cancelled; an in-flight command finishes before the new state
	// is applied, so an old startup retry cannot overwrite a user change.
	useEffect(() => {
		if (windowLabel !== "main" || !systemSettingsReady) return;

		let cancelled = false;
		let started = false;
		let attempts = 0;
		let startTimer: number | undefined;
		let splashTimer: number | undefined;
		let retryTimer: number | undefined;
		let settleTimer: number | undefined;
		let unlistenSplash: (() => void) | undefined;

		const reconcile = () => {
			systemSyncQueue.current = systemSyncQueue.current
				.catch(() => {})
				.then(async () => {
					if (cancelled) return;
					try {
						if (dockEnabled) {
							if (!appliedDock.current?.enabled) {
								await invoke("init_dock", { mode: dockMode });
								appliedDock.current = { enabled: true, mode: dockMode };
							} else if (appliedDock.current.mode !== dockMode) {
								await invoke("change_dock_mode", { mode: dockMode });
								appliedDock.current = { enabled: true, mode: dockMode };
							}
						} else if (appliedDock.current?.enabled !== false) {
							await invoke("toggle_dock", { enable: false });
							appliedDock.current = { enabled: false, mode: dockMode };
						}
						if (cancelled) return;
						const effectiveNotchMode = notchEnabled ? notchMode : "peek";
						if (appliedNotchMode.current !== effectiveNotchMode) {
							await invoke("change_notch_mode", { mode: effectiveNotchMode });
							appliedNotchMode.current = effectiveNotchMode;
						}
						if (cancelled) return;
						await invoke("sync_appbar");
						if (cancelled) return;
						const wasInitialSync = !initialSystemSyncDone.current;
						initialSystemSyncDone.current = true;
						if (wasInitialSync) {
							if (
								notchEnabled &&
								(notchMode === "peek" ||
									notchMode === "smart" ||
									(notchMode === "work" &&
										!(notchWorkDelayRef.current === "never" && isOverlappedRef.current)))
							) {
								triggerEventPeek(4000);
							}
							settleTimer = window.setTimeout(() => {
								if (!cancelled) {
									systemSyncQueue.current = systemSyncQueue.current
										.catch(() => {})
										.then(() => invoke<void>("sync_appbar"))
										.catch((error) => console.error("AppBar settle failed", error));
								}
							}, 1000);
						}
					} catch (error) {
						console.error("Window reconciliation failed", error);
						if (!cancelled && attempts++ < 1) {
							retryTimer = window.setTimeout(reconcile, 1000);
						}
					}
				});
		};

		const start = () => {
			if (cancelled || started) return;
			started = true;
			splashDone.current = true;
			if (splashTimer !== undefined) window.clearTimeout(splashTimer);
			unlistenSplash?.();
			startTimer = window.setTimeout(reconcile, initialSystemSyncDone.current ? 0 : 400);
		};

		if (waitForStartupSplash && !splashDone.current && !initialSystemSyncDone.current) {
			void listen("splash-done", start)
				.then((unlisten) => {
					if (cancelled || started) unlisten();
					else unlistenSplash = unlisten;
				})
				.catch(() => start());
			splashTimer = window.setTimeout(start, 6000);
		} else {
			start();
		}

		return () => {
			cancelled = true;
			for (const timer of [startTimer, splashTimer, retryTimer, settleTimer]) {
				if (timer !== undefined) window.clearTimeout(timer);
			}
			unlistenSplash?.();
		};
	}, [windowLabel, systemSettingsReady, waitForStartupSplash, dockEnabled, dockMode, notchMode, notchEnabled]);

	// Notch panel mode state: 'music', 'calendar', 'command-center', 'shelf', or 'status'
	const [notchPanelMode, setNotchPanelMode] = useState<NotchPanelMode>("status");

	const canShowNotificationBanner =
		!showAthanBanner && !isOpen && (notchPanelMode === "status" || notchPanelMode === "music");
	const winNotifications = useWindowsNotifications({
		windowLabel,
		notificationsEnabled,
		notificationsNotchEnabled,
		notificationsSilent,
		isHovered,
		isNotchHovered,
		isVisible,
		canShowBanner: canShowNotificationBanner,
		notchMode,
		triggerEventPeek
	});
	const showNotificationBanner = Boolean(winNotifications.activeBanner) && canShowNotificationBanner;

	useEffect(() => {
		setNotificationBannerOpen(showNotificationBanner);
	}, [showNotificationBanner]);

	// Shelf: files and selected text stashed in the notch via drag-and-drop.
	// Files are stored as plain paths (references, never copies). Session-scoped
	// by default; the zenith-shelf-persist setting keeps items across restarts.
	const [shelfItems, setShelfItems] = useState<ShelfItem[]>(() => {
		if (localStorage.getItem("zenith-shelf-persist") !== "true") return [];
		try {
			const saved = localStorage.getItem("zenith-shelf-items");
			const parsed = saved ? JSON.parse(saved) : [];
			if (!Array.isArray(parsed)) return [];
			return parsed
				.filter((i): i is ShelfItem => {
					if (typeof i?.id !== "string" || typeof i?.name !== "string") return false;
					// Items stored before text support have no `type`; treat as files.
					if (i.type === "text") return typeof i.text === "string";
					return typeof i.path === "string";
				})
				.map((i) => ({ ...i, type: i.type === "text" ? "text" : "file" }));
		} catch {
			return [];
		}
	});
	useEffect(() => {
		try {
			if (shelfPersist) {
				localStorage.setItem("zenith-shelf-items", JSON.stringify(shelfItems));
			} else {
				localStorage.removeItem("zenith-shelf-items");
			}
		} catch {
			/* storage full or unavailable — shelf just won't persist */
		}
	}, [shelfItems, shelfPersist]);

	// Drop file references whose files are gone (moved/deleted/drive unplugged)
	// once at startup, so a persisted shelf does not accumulate dead entries.
	// Text items are always kept.
	const shelfPrunedRef = useRef(false);
	useEffect(() => {
		if (shelfPrunedRef.current) return;
		shelfPrunedRef.current = true;
		const filePaths = shelfItems
			.filter((i) => i.type === "file" && i.path)
			.map((i) => i.path as string);
		if (filePaths.length === 0) return;
		invoke<string[]>("shelf_prune", { paths: filePaths })
			.then((existing) => {
				const alive = new Set(existing);
				setShelfItems((prev) => {
					const kept = prev.filter(
						(i) => i.type !== "file" || (i.path !== undefined && alive.has(i.path))
					);
					return kept.length === prev.length ? prev : kept;
				});
			})
			.catch(() => {});
		// eslint-disable-next-line react-hooks/exhaustive-deps
	}, []);

	// Previews are generated lazily per path and cached. Images, PDFs, Office
	// files with a saved thumbnail, and anything Windows can thumbnail (videos,
	// folders...) show a picture; documents and text files show their opening
	// text; the rest fall back to an icon for their type. Text items render
	// their content.
	const [shelfThumbs, setShelfThumbs] = useState<Record<string, ShelfPreview>>({});
	const shelfThumbPending = useRef<Set<string>>(new Set());
	useEffect(() => {
		for (const item of shelfItems) {
			if (item.type !== "file" || !item.path) continue;
			const path = item.path;
			if (shelfThumbs[path] !== undefined || shelfThumbPending.current.has(path)) continue;
			shelfThumbPending.current.add(path);
			// The item may be removed while this is in flight; don't resurrect
			// a stale cache entry.
			const storeThumb = (preview: ShelfPreview) =>
				setShelfThumbs((prev) => {
					if (!shelfItemsRef.current.some((i) => i.path === path)) return prev;
					return { ...prev, [path]: preview };
				});
			invoke<ShelfPreview>("shelf_thumbnail", { path })
				.then(storeThumb)
				.catch(() => storeThumb({ thumb: null, text: null, folder: false }))
				.finally(() => shelfThumbPending.current.delete(path));
		}
	}, [shelfItems, shelfThumbs]);

	// Drop cached thumbnails for items that left the shelf so the cache cannot
	// grow without bound over a long session (each entry is a data URI).
	useEffect(() => {
		const current = new Set(shelfItems.filter((i) => i.path).map((i) => i.path as string));
		setShelfThumbs((prev) => {
			const keys = Object.keys(prev);
			if (keys.every((k) => current.has(k))) return prev;
			const next: Record<string, ShelfPreview> = {};
			for (const k of keys) {
				if (current.has(k)) next[k] = prev[k];
			}
			return next;
		});
	}, [shelfItems]);

	// Native drag preview for items without a thumbnail.
	const [shelfDragIcon, setShelfDragIcon] = useState<string | null>(null);
	useEffect(() => {
		invoke<string | null>("shelf_drag_icon")
			.then(setShelfDragIcon)
			.catch(() => {});
	}, []);

	// LAN Drop QR sharing state
	type LanDropSession = {
		url: string;
		ip: string;
		port: number;
		token: string;
		file_count: number;
		expires_in_secs: number;
		connected: boolean;
	};
	const [lanDropSession, setLanDropSession] = useState<LanDropSession | null>(null);
	const [lanDropRemaining, setLanDropRemaining] = useState(0);
	const [lanDropConnected, setLanDropConnected] = useState(false);
	const [lanDropError, setLanDropError] = useState<string | null>(null);
	const [lanDropCopied, setLanDropCopied] = useState(false);
	const [lanDropLoading, setLanDropLoading] = useState(false);

	type OnlineShareResult = {
		url: string;
		provider: string;
		is_live_tunnel: boolean;
		local_url: string | null;
		expires_label: string;
	};
	const [onlineShareResult, setOnlineShareResult] = useState<OnlineShareResult | null>(null);
	const [onlineShareLoading, setOnlineShareLoading] = useState(false);
	const [onlineShareStatus, setOnlineShareStatus] = useState<string | null>(null);
	const [onlineShareError, setOnlineShareError] = useState<string | null>(null);
	const [onlineShareCopied, setOnlineShareCopied] = useState(false);

	const onlineShareSvg = useMemo(
		() => (onlineShareResult ? qrToSvgPaths(onlineShareResult.url, 4) : null),
		[onlineShareResult]
	);

	const stopOnlineShare = useCallback(async () => {
		const wasTunnel = onlineShareResult?.is_live_tunnel;
		setOnlineShareResult(null);
		setOnlineShareStatus(null);
		setOnlineShareError(null);
		setOnlineShareCopied(false);
		if (wasTunnel) {
			await invoke("online_share_stop_tunnel").catch(() => {});
		}
	}, [onlineShareResult]);

	const startOnlineShare = useCallback(
		async (overrideItems?: ShelfItem[]) => {
			const itemsToShare = overrideItems ?? shelfItemsRef.current;
			const provider = localStorage.getItem("zenith-share-provider") || "tunnel";
			if (onlineShareLoading || (itemsToShare.length === 0 && provider !== "tunnel")) return;
			setOnlineShareLoading(true);
			setOnlineShareError(null);
			setOnlineShareStatus(t.notchUi.shelfOnlineSharePreparing);
			try {
				const payload = itemsToShare.map((item) => ({
					path: item.type === "file" ? (item.path ?? null) : null,
					name: item.name,
					text: item.type === "text" ? (item.text ?? "") : null
				}));
				const res = await invoke<OnlineShareResult>("online_share_items", {
					input: {
						items: payload,
						lang
					}
				});
				setOnlineShareResult(res);
				setOnlineShareStatus(null);
				const autoCopy = localStorage.getItem("zenith-share-auto-copy") !== "false";
				if (autoCopy) {
					void writeText(res.url);
					setOnlineShareCopied(true);
					window.setTimeout(() => setOnlineShareCopied(false), 1800);
				}
			} catch (e: any) {
				const msg = typeof e === "string" ? e : t.notchUi.shelfOnlineShareError;
				setOnlineShareError(msg);
				setOnlineShareStatus(null);
			} finally {
				setOnlineShareLoading(false);
			}
		},
		[onlineShareLoading, lang, t.notchUi.shelfOnlineSharePreparing, t.notchUi.shelfOnlineShareError]
	);

	const pickAndStartOnlineShare = useCallback(async () => {
		if (onlineShareLoading || lanDropLoading) return;
		const provider = localStorage.getItem("zenith-share-provider") || "tunnel";
		if (provider === "tunnel") {
			await startOnlineShare([]);
			return;
		}
		try {
			const { open } = await import("@tauri-apps/plugin-dialog");
			const selected = await open({ multiple: true });
			const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
			if (paths.length === 0) return;
			addShelfItems(paths, "local");
			const items: ShelfItem[] = paths.map((p) => ({
				id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
				type: "file",
				name: p.split("\\").pop()?.split("/").pop() || p,
				path: p,
				timestamp: Date.now(),
				source: "local"
			}));
			await startOnlineShare(items);
		} catch {}
	}, [onlineShareLoading, lanDropLoading, startOnlineShare]);

	useEffect(() => {
		if (windowLabel !== "main") return;
		const unsub = listen<{ stage: string; message: string }>("online-share-status", (e) => {
			if (e.payload?.stage === "ready") {
				setOnlineShareStatus(null);
			} else if (e.payload?.stage === "downloading_tool") {
				setOnlineShareStatus(t.notchUi.shelfOnlineShareDownloadingTool);
			} else if (e.payload?.stage === "starting_tunnel") {
				setOnlineShareStatus(t.notchUi.shelfOnlineShareStartingTunnel);
			} else if (e.payload?.stage === "uploading") {
				setOnlineShareStatus(t.notchUi.shelfOnlineShareUploading);
			}
		});
		return () => {
			void unsub.then((f) => f());
		};
	}, [windowLabel, t.notchUi]);

	const lanDropSvg = useMemo(
		() => (lanDropSession ? qrToSvgPaths(lanDropSession.url, 4) : null),
		[lanDropSession]
	);

	const stopLanDrop = useCallback(async () => {
		setLanDropSession(null);
		setLanDropRemaining(0);
		setLanDropConnected(false);
		setLanDropError(null);
		await invoke("lan_drop_stop").catch(() => {});
	}, []);

	const startLanDrop = useCallback(async () => {
		if (lanDropLoading) return;
		setLanDropLoading(true);
		setLanDropError(null);
		try {
			const payload = shelfItemsRef.current.map((item) => ({
				path: item.type === "file" ? (item.path ?? null) : null,
				name: item.name,
				text: item.type === "text" ? (item.text ?? "") : null
			}));
			const info = await invoke<LanDropSession>("lan_drop_start", {
				items: payload,
				lang
			});
			setLanDropSession(info);
			setLanDropRemaining(info.expires_in_secs);
			setLanDropConnected(Boolean(info.connected));
		} catch (e) {
			const msg = typeof e === "string" ? e : t.notchUi.shelfLanDropError;
			setLanDropError(msg);
		} finally {
			setLanDropLoading(false);
		}
	}, [lanDropLoading, lang, t.notchUi.shelfLanDropError]);

	useEffect(() => {
		if (!lanDropSession || lanDropConnected) return;
		const timer = window.setInterval(() => {
			setLanDropRemaining((prev) => (prev <= 1 ? 0 : prev - 1));
		}, 1000);
		return () => window.clearInterval(timer);
	}, [lanDropSession, lanDropConnected]);

	useEffect(() => {
		if (windowLabel !== "main") return;
		const unsubs = [
			listen<{ path: string; name: string; size: number }>("lan-drop-received", (e) => {
				if (e.payload?.path) {
					addShelfItems([e.payload.path], "lan-drop");
					showShelfNotice(t.notchUi.shelfLanDropReceived(e.payload.name));
				}
			}),
			listen<{ name: string }>("lan-drop-downloaded", (e) => {
				if (e.payload?.name) {
					showShelfNotice(t.notchUi.shelfLanDropDownloaded(e.payload.name));
				}
			}),
			listen("lan-drop-connected", () => {
				setLanDropConnected(true);
			}),
			listen("lan-drop-closed", () => {
				setLanDropSession(null);
				setLanDropRemaining(0);
				setLanDropConnected(false);
			})
		];
		return () => {
			unsubs.forEach((p) => p.then((f) => f()));
		};
	}, [windowLabel, t.notchUi]);

	// Picking a file back up is a drag-out gesture: press, move past a small
	// threshold, and the OS takes over the drag. A press without movement is a
	// plain click that opens the file (or copies text items).
	const shelfPointerRef = useRef<{ id: string; x: number; y: number; dragging: boolean } | null>(
		null
	);
	// Timestamp of the last drop onto the notch. A drop recorded during our
	// own drag-out means the item came back to the notch (pointer still over
	// it), which decides whether the drag cleanup clears the hover flags.
	const shelfSelfDropAtRef = useRef(0);
	// True while our own drag-out is running, so the drag-enter we receive when
	// it starts over the notch does not flash the hover outline or re-open it.
	const shelfSelfDragRef = useRef(false);
	const handleShelfPointerDown = (e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => {
		if (e.button !== 0) return;
		// Text items have no native drag-out; a click copies them.
		if (item.type !== "file" || !item.path) return;
		// The remove button must keep receiving its own click; capturing the
		// pointer on the tile would retarget it.
		if ((e.target as HTMLElement).closest(".shelf-tile-remove")) return;
		e.stopPropagation();
		e.currentTarget.setPointerCapture(e.pointerId);
		shelfPointerRef.current = { id: item.id, x: e.clientX, y: e.clientY, dragging: false };
	};
	const handleShelfPointerMove = (e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => {
		const st = shelfPointerRef.current;
		if (!st || st.id !== item.id || st.dragging) return;
		if (Math.hypot(e.clientX - st.x, e.clientY - st.y) < 6) return;
		if (!item.path) return;
		const path = item.path;
		const icon = shelfThumbs[path]?.thumb ?? shelfDragIcon;
		if (!icon) return;
		st.dragging = true;
		// Picking an item up is a deliberate act; don't let the post-drop
		// auto-close fire mid-drag.
		clearShelfCollapse();
		shelfSelfDragRef.current = true;
		const dragStartedAt = Date.now();
		startDrag({ item: [path], icon })
			.catch((err) => console.error("[shelf] drag out failed:", path, err))
			.finally(() => {
				shelfSelfDragRef.current = false;
				// A drop recorded during this drag means it landed back on the
				// notch, so the pointer is still over it. Otherwise the native
				// drag owned the pointer and the webview never saw it leave —
				// release the hover state (flags AND the resting mode) or the
				// shelf panel stays expanded. The command also makes the
				// backend re-evaluate its edge-hover state immediately.
				const droppedOnSelf = shelfSelfDropAtRef.current >= dragStartedAt;
				if (!droppedOnSelf) {
					releaseNotchHover();
					invoke("set_notch_hovered", { hovered: false }).catch(() => {});
				}
			});
	};
	const handleShelfTileClick = (e: React.MouseEvent<HTMLDivElement>, item: ShelfItem) => {
		e.stopPropagation();
		const st = shelfPointerRef.current;
		shelfPointerRef.current = null;
		// Only this tile's own drag suppresses the click; a stale flag from a
		// previous tile's drag-out must not swallow it.
		if (st && st.id === item.id && st.dragging) return;
		openShelfItem(item);
	};

	// Wheel scrolling for the shelf strip: ease towards a target instead of
	// jumping, so wheel and trackpad input both feel fluid.
	const shelfScrollTargetRef = useRef<number | null>(null);
	const shelfGridRef = useRef<HTMLDivElement>(null);
	// Whether the shelf row overflows, so it gets room for its scrollbar.
	const [shelfOverflowing, setShelfOverflowing] = useState(false);
	// Measured against the open shelf's width (380px minus its 14px side
	// padding) rather than the live one, which is still growing while the
	// notch animates open. A removed tile stays in the row until its exit
	// animation ends, so the row is measured again then.
	const measureShelfOverflow = useCallback(() => {
		const el = shelfGridRef.current;
		setShelfOverflowing(!!el && el.scrollWidth > 380 - 28 + 1);
	}, []);
	useLayoutEffect(measureShelfOverflow, [shelfItems, notchPanelMode, measureShelfOverflow]);
	const shelfScrollRafRef = useRef<number | null>(null);
	// The wheel scrolls the row from anywhere over the shelf view, not just
	// over the tiles. Mice that report lines instead of pixels are scaled up.
	const handleShelfWheel = (e: React.WheelEvent<HTMLDivElement>) => {
		const el = shelfGridRef.current;
		if (!el) return;
		const max = el.scrollWidth - el.clientWidth;
		if (max <= 0) return;
		const unit = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? el.clientWidth : 1;
		const base = shelfScrollTargetRef.current ?? el.scrollLeft;
		shelfScrollTargetRef.current = Math.max(0, Math.min(max, base + (e.deltaY + e.deltaX) * unit));
		if (shelfScrollRafRef.current !== null) return;
		const step = () => {
			const target = shelfScrollTargetRef.current;
			if (target === null) {
				shelfScrollRafRef.current = null;
				return;
			}
			const diff = target - el.scrollLeft;
			if (Math.abs(diff) < 0.5) {
				el.scrollLeft = target;
				shelfScrollTargetRef.current = null;
				shelfScrollRafRef.current = null;
				return;
			}
			const before = el.scrollLeft;
			el.scrollLeft += diff * 0.22;
			// At fractional display scales a small step can round back to the
			// same position; finish the move instead of stalling short of it.
			if (el.scrollLeft === before) {
				el.scrollLeft = target;
				shelfScrollTargetRef.current = null;
				shelfScrollRafRef.current = null;
				return;
			}
			shelfScrollRafRef.current = requestAnimationFrame(step);
		};
		shelfScrollRafRef.current = requestAnimationFrame(step);
	};

	// The shelf closes itself shortly after a drop so the notch does not stay
	// expanded. Hovering it cancels the timer; leaving collapses it.
	const shelfCollapseTimer = useRef<number | null>(null);
	// What the collapsed notch shows (see collapsedMode). Refs let the drop
	// listener and the backend pointer-left event, both mounted once, act on
	// the current state.
	const restingModeRef = useRef<NotchPanelMode>("status");
	const notchPanelModeRef = useRef<NotchPanelMode>("status");
	const rememberPanelRef = useRef<(panel: NotchPanel) => void>(() => {});
	const notchPinnedRef = useRef(false);
	const releaseDeferredRef = useRef(false);
	const clockHoverTimerRef = useRef<number | null>(null);
	const cancelClockHover = useCallback(() => {
		if (clockHoverTimerRef.current !== null) {
			window.clearTimeout(clockHoverTimerRef.current);
			clockHoverTimerRef.current = null;
		}
	}, []);
	useEffect(() => cancelClockHover, [cancelClockHover]);

	// Shared hover-release, called on DOM hover end and when the backend
	// reports the pointer left the (now click-through) notch window. Closes an
	// open notch, remembering its panel, and returns to the resting mode.
	const releaseNotchHover = () => {
		cancelClockHover();
		// A view being typed into (a Wi-Fi password) keeps the notch open; the
		// release happens once it lets go, if the pointer is still away.
		if (notchPinnedRef.current) {
			releaseDeferredRef.current = true;
			return;
		}
		setIsHovered(false);
		setIsNotchHovered(false);
		if (isOpenRef.current) {
			const panel = asNotchPanel(notchPanelModeRef.current);
			if (panel && rememberPanelEnabledRef.current) rememberPanelRef.current(panel);
			if (
				showFixedWingsRef.current &&
				(notchPanelModeRef.current === "command-center" ||
					notchPanelModeRef.current === "wifi" ||
					notchPanelModeRef.current === "bluetooth" ||
					notchPanelModeRef.current === "notifications")
			) {
				startRightCcClose();
			}
			setIsOpen(false);
		}
		if (showAthanBanner) {
			return;
		}
		if (notchPanelModeRef.current === "translator" && notchTranslationOpenRef.current) {
			return;
		}
		if (notchPanelModeRef.current === "converter" && notchConverterOpenRef.current) {
			return;
		}
		if (notchPanelModeRef.current === "voice" && voiceOpenRef.current) {
			return;
		}
		if (notificationBannerOpenRef.current) {
			return;
		}
		setNotchPanelMode((prev) =>
			prev === "music" ||
			prev === "command-center" ||
			prev === "calendar" ||
			prev === "prayer" ||
			prev === "tasks" ||
			prev === "ai-chat" ||
			prev === "automations" ||
			prev === "clipboard" ||
			prev === "status" ||
			prev === "shelf" ||
			prev === "wifi" ||
			prev === "bluetooth"
				? restingModeRef.current
				: prev
		);
	};

	const clearShelfCollapse = () => {
		if (shelfCollapseTimer.current !== null) {
			window.clearTimeout(shelfCollapseTimer.current);
			shelfCollapseTimer.current = null;
		}
	};

	const collapseShelfSoon = (delay = 1800) => {
		clearShelfCollapse();
		shelfCollapseTimer.current = window.setTimeout(() => {
			shelfCollapseTimer.current = null;
			if (notchPanelModeRef.current !== "shelf") return;
			setIsOpen(false);
			setNotchPanelMode(restingModeRef.current);
		}, delay);
	};

	const removeShelfItem = (id: string) => {
		const next = shelfItems.filter((i) => i.id !== id);
		setShelfItems(next);
		if (next.length === 0 && notchPanelMode === "shelf") {
			// Nothing left to show: an open notch moves to the remembered panel,
			// a closed one to its resting mode, instead of an empty shelf.
			clearShelfCollapse();
			setNotchPanelMode(isOpen ? openingPanel() : restingModeRef.current);
		}
	};

	// A full shelf never evicts silently: whatever fits is added and the rest
	// is reported. Reads through a ref so the drop listener (mounted once) sees
	// the current list.
	const shelfItemsRef = useRef<ShelfItem[]>(shelfItems);
	shelfItemsRef.current = shelfItems;
	// Tiles that were just added get an entrance animation; ones restored when
	// the panel reopens do not (the panel itself already fades in).
	const shelfNewIdsRef = useRef<Set<string>>(new Set());
	const markShelfNew = (ids: string[]) => {
		for (const id of ids) shelfNewIdsRef.current.add(id);
		window.setTimeout(() => {
			for (const id of ids) shelfNewIdsRef.current.delete(id);
		}, 900);
	};
	const [shelfNotice, setShelfNotice] = useState<string | null>(null);
	const shelfNoticeTimer = useRef<number | null>(null);
	const showShelfNotice = (message: string) => {
		setShelfNotice(message);
		if (shelfNoticeTimer.current !== null) window.clearTimeout(shelfNoticeTimer.current);
		shelfNoticeTimer.current = window.setTimeout(() => {
			shelfNoticeTimer.current = null;
			setShelfNotice(null);
		}, 2600);
	};

	const addShelfItems = (paths: string[], source: "local" | "lan-drop" = "local") => {
		if (paths.length === 0) return;
		const prev = shelfItemsRef.current;
		const existing = new Set(prev.filter((i) => i.path).map((i) => i.path));
		const fresh: ShelfItem[] = [];
		for (const p of paths) {
			if (existing.has(p)) continue;
			existing.add(p);
			fresh.push({
				id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
				type: "file",
				name: p.split("\\").pop()?.split("/").pop() || p,
				path: p,
				timestamp: Date.now(),
				source
			});
		}
		if (fresh.length === 0) return;

		const room = Math.max(0, SHELF_MAX_ITEMS - prev.length);
		if (room === 0) {
			showShelfNotice(`Shelf is full (${SHELF_MAX_ITEMS}) — remove an item first`);
			return;
		}
		if (fresh.length > room) {
			showShelfNotice(`Shelf is full — added ${room} of ${fresh.length} items`);
		}
		const added = fresh.slice(0, room);
		markShelfNew(added.map((i) => i.id));
		setShelfItems([...added, ...prev]);
	};

	const addShelfText = (text: string) => {
		const prev = shelfItemsRef.current;
		if (prev.some((i) => i.type === "text" && i.text === text)) return;
		if (prev.length >= SHELF_MAX_ITEMS) {
			showShelfNotice(`Shelf is full (${SHELF_MAX_ITEMS}) — remove an item first`);
			return;
		}
		const item: ShelfItem = {
			id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
			type: "text",
			name: text.trim().replace(/\s+/g, " ").slice(0, 48),
			text,
			timestamp: Date.now()
		};
		markShelfNew([item.id]);
		setShelfItems([item, ...prev]);
	};
	addShelfTextRef.current = addShelfText;

	// Files open in their default app; text items are copied to the clipboard
	// so they can be pasted anywhere. A file that no longer exists is reported
	// and dropped from the shelf.
	const openShelfItem = (item: ShelfItem) => {
		if (item.type === "text") {
			if (!item.text) return;
			writeText(item.text)
				.then(() => showShelfNotice(nu.shelfCopied))
				.catch((e) => console.error("[shelf] copy failed:", e));
			return;
		}
		if (item.path) {
			const path = item.path;
			invoke("shelf_open", { path }).catch(async (e) => {
				console.error("[shelf] open failed:", path, e);
				// Only a confirmed-missing file leaves the shelf; a transient
				// failure (e.g. no association) must not remove it.
				const alive = await invoke<string[]>("shelf_prune", { paths: [path] }).catch(() => null);
				if (alive && alive.length === 0) {
					showShelfNotice(nu.shelfPruned);
					removeShelfItem(item.id);
				} else {
					showShelfNotice(nu.shelfOpenError);
				}
			});
		}
	};

	// Shelf drag-and-drop plumbing. The backend registers its own OLE drop
	// target (src-tauri/src/shelf.rs) because wry's target can go stale when
	// WebView2 recreates its render child; it emits the shelf-drag-* events
	// below. Drag-enter switches to the shelf panel (restoring the previous
	// mode on cancel); drop stashes the real file paths.
	const [isDragHovering, setIsDragHovering] = useState(false);
	const shelfPrevModeRef = useRef<NotchPanelMode>("status");
	const shelfPrevOpenRef = useRef(false);
	const shelfDragActiveRef = useRef(false);
	const aiDragPrevModeRef = useRef<NotchPanelMode>("status");
	const aiDragPrevOpenRef = useRef(false);
	const aiDragActiveRef = useRef(false);
	useEffect(() => {
		let unlisteners: (() => void)[] = [];
		let cancelled = false;

		const shouldRouteDropToAi = () =>
			aiChatEnabledRef.current &&
			(notchPanelModeRef.current === "ai-chat" ||
				(!isOpenRef.current && lastPanelRef.current === "ai-chat"));

		const enter = (event: { payload: { paths?: string[]; text?: string } }) => {
			// Our own drag-out starts with the cursor over the notch; ignore
			// the enter it causes instead of flashing the hover state.
			if (shelfSelfDragRef.current) return;
			console.info("[shelf] drag-enter:", event.payload.paths ?? event.payload.text);
			setIsDragHovering(true);
			const prev = notchPanelModeRef.current;
			const hasPaths = (event.payload.paths?.length ?? 0) > 0;
			if (hasPaths && shouldRouteDropToAi()) {
				if (!isOpenRef.current || prev !== "ai-chat") {
					aiDragPrevModeRef.current = prev;
					aiDragPrevOpenRef.current = isOpenRef.current;
					aiDragActiveRef.current = true;
					setIsOpen(true);
					setNotchPanelMode("ai-chat");
				}
				return;
			}
			if (prev === "shelf") return;
			shelfPrevModeRef.current = prev;
			shelfPrevOpenRef.current = isOpenRef.current;
			shelfDragActiveRef.current = true;
			setIsOpen(true);
			setNotchPanelMode("shelf");
		};
		const leave = () => {
			setIsDragHovering(false);
			if (aiDragActiveRef.current) {
				aiDragActiveRef.current = false;
				if (notchPanelModeRef.current === "ai-chat") {
					setIsOpen(aiDragPrevOpenRef.current);
					setNotchPanelMode(aiDragPrevModeRef.current);
				}
			}
			if (shelfDragActiveRef.current) {
				shelfDragActiveRef.current = false;
				if (notchPanelModeRef.current === "shelf") {
					setIsOpen(shelfPrevOpenRef.current);
					setNotchPanelMode(shelfPrevModeRef.current);
				}
			}
		};
		const drop = (event: { payload: { paths?: string[]; text?: string } }) => {
			setIsDragHovering(false);
			const wasAiDrag = aiDragActiveRef.current;
			aiDragActiveRef.current = false;
			shelfDragActiveRef.current = false;
			shelfSelfDropAtRef.current = Date.now();
			const paths = event.payload.paths ?? [];
			const text = event.payload.text;
			if (
				paths.length > 0 &&
				(wasAiDrag || shouldRouteDropToAi())
			) {
				setIsOpen(true);
				setNotchPanelMode("ai-chat");
				setPendingAiDropPaths(paths);
				return;
			}
			console.info("[shelf] drop:", paths.length > 0 ? paths : text);
			if (paths.length === 0 && !text) return;
			if (paths.length > 0) addShelfItems(paths);
			if (text) addShelfText(text);
			setIsOpen(true);
			setNotchPanelMode("shelf");
			collapseShelfSoon();
		};

		Promise.all([
			listen<{ paths?: string[]; text?: string }>("shelf-drag-enter", enter),
			listen("shelf-drag-leave", leave),
			listen<{ paths?: string[]; text?: string }>("shelf-drag-drop", drop)
		])
			.then((fns) => {
				if (cancelled) {
					fns.forEach((fn) => fn());
				} else {
					unlisteners = fns;
				}
			})
			.catch((e) => console.error("[shelf] drag-drop listener failed:", e));

		invoke("setup_shelf_drop").catch((e) => console.error("[shelf] drop target setup failed:", e));

		return () => {
			cancelled = true;
			unlisteners.forEach((fn) => fn());
		};
	}, []);

	const dismissNotchTranslation = useCallback(() => {
		setNotchTranslation(null);
		setNotchTranslationCopied(false);
		setNotchTranslationRemainingPct(100);
		setIsOpen(false);
		setNotchPanelMode(restingModeRef.current);
	}, []);

	// Listen for translator results routed to the notch.
	useEffect(() => {
		if (windowLabel && windowLabel !== "main") return;
		let unlisten: (() => void) | undefined;
		listen<{
			status: "idle" | "loading" | "result";
			title?: string;
			text?: string;
			error?: boolean;
			font_size?: number;
			timeout_sec?: number;
		}>("translator-notch-state", (ev) => {
			const p = ev.payload;
			if (!p || p.status === "idle") {
				dismissNotchTranslation();
				return;
			}
			const nextTimeout = Math.max(3, p.timeout_sec ?? 12);
			setNotchTranslation({
				id: Date.now(),
				status: p.status === "loading" ? "loading" : "result",
				title: p.title || "المترجم الفوري",
				text: p.text || "",
				error: Boolean(p.error),
				fontSize: p.font_size ?? 15,
				timeoutSec: nextTimeout
			});
			setNotchTranslationCopied(false);
			setNotchTranslationRemainingPct(100);
			setIsOpen(true);
			setNotchPanelMode("translator");
			if (notchMode === "peek" || notchMode === "smart" || notchMode === "work") {
				triggerEventPeek(p.status === "loading" ? 15000 : nextTimeout * 1000);
			}
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});

		return () => {
			unlisten?.();
		};
	}, [windowLabel, notchMode, triggerEventPeek, dismissNotchTranslation]);

	// Auto-dismiss notch translation after timeoutSec (paused while hovering the notch).
	useEffect(() => {
		if (!notchTranslation || notchTranslation.status !== "result" || isHovered || isNotchHovered) {
			return;
		}
		const totalMs = Math.max(3, notchTranslation.timeoutSec) * 1000;
		const tickMs = 200;
		let elapsed = ((100 - notchTranslationRemainingPct) / 100) * totalMs;

		const timer = window.setInterval(() => {
			elapsed += tickMs;
			const pct = Math.max(0, 100 - (elapsed / totalMs) * 100);
			setNotchTranslationRemainingPct(pct);
			if (elapsed >= totalMs) {
				window.clearInterval(timer);
				dismissNotchTranslation();
			}
		}, tickMs);

		return () => window.clearInterval(timer);
		// Re-run only when hover toggles or a new result payload arrives.
		// eslint-disable-next-line react-hooks/exhaustive-deps
	}, [notchTranslation?.id, notchTranslation?.status, isHovered, isNotchHovered, dismissNotchTranslation]);

	// Return to the resting view if another panel replaced "translator".
	useEffect(() => {
		if (notchTranslation && notchPanelMode !== "translator") {
			setNotchTranslation(null);
		}
	}, [notchTranslation, notchPanelMode]);

	const dismissNotchConverterToast = useCallback(() => {
		setNotchConverterToast(null);
		setIsOpen(false);
		setNotchPanelMode(restingModeRef.current);
	}, []);

	// Listen for finished file conversions and show a concise Notch toast.
	useEffect(() => {
		if (windowLabel && windowLabel !== "main") return;
		let cancelled = false;
		let unlisten: (() => void) | undefined;

		listen<{
			jobId?: string;
			status?: string;
			targetFormat?: string;
			targetLabel?: string;
			inputs?: string[];
			outputs?: string[];
			error?: string;
		}>("converter-job-finished", (ev) => {
			if (cancelled || !isVisibleRef.current) return;
			const p = ev.payload;
			if (!p || p.status === "cancelled") return;

			const isSuccess = p.status === "completed" || p.status === "done";
			const isFailure = p.status === "failed" || p.status === "error";
			if (!isSuccess && !isFailure) return;

			const jobId = typeof p.jobId === "string" ? p.jobId.trim() : "";
			if (jobId) {
				if (seenConverterJobIdsRef.current.has(jobId)) return;
				seenConverterJobIdsRef.current.add(jobId);
				if (seenConverterJobIdsRef.current.size > 32) {
					const oldest = seenConverterJobIdsRef.current.values().next().value;
					if (oldest !== undefined) seenConverterJobIdsRef.current.delete(oldest);
				}
			}

			const fmt = (p.targetFormat || "").trim();
			const label = (p.targetLabel || "").trim() || (fmt ? fmt.toUpperCase() : "");

			setNotchConverterToast({
				id: Date.now(),
				status: isSuccess ? "completed" : "failed",
				targetFormat: fmt,
				targetLabel: label,
				inputs: Array.isArray(p.inputs) ? p.inputs : [],
				outputs: Array.isArray(p.outputs) ? p.outputs : [],
				error: typeof p.error === "string" && p.error.trim() ? p.error.trim() : undefined
			});
			setIsOpen(true);
			setNotchPanelMode("converter");
			if (notchMode === "peek" || notchMode === "smart") {
				triggerEventPeek(5000);
			}
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, [windowLabel, notchMode, triggerEventPeek]);

	// Auto-dismiss converter toast after ~5s (paused while hovering the notch).
	useEffect(() => {
		if (!notchConverterToast || isHovered || isNotchHovered) {
			return;
		}
		const timer = window.setTimeout(() => {
			dismissNotchConverterToast();
		}, 5000);

		return () => window.clearTimeout(timer);
	}, [notchConverterToast?.id, isHovered, isNotchHovered, dismissNotchConverterToast]);

	// Dismiss converter toast if fullscreen activates or another panel replaces "converter".
	useEffect(() => {
		if (!isVisible && notchConverterToast) {
			dismissNotchConverterToast();
		}
	}, [isVisible, notchConverterToast, dismissNotchConverterToast]);

	useEffect(() => {
		if (notchConverterToast && notchPanelMode !== "converter") {
			setNotchConverterToast(null);
		}
	}, [notchConverterToast, notchPanelMode]);

	// Window height is now kept constant to prevent rendering layout lag and sharp corners

	const lastScrollTime = useRef(0);
	const handleWheel = (e: React.WheelEvent) => {
		const target = e.target as HTMLElement;
		if (
			target.closest(".calendar-grid") ||
			target.closest(".timer-column") ||
			target.closest(".shelf-content") ||
			target.closest(".qp-list") ||
			target.closest(".prayer-split-view") ||
			target.closest(".tasks-content-pane") ||
			target.closest(".ai-chat-messages") ||
			target.closest(".ai-chat-history-list") ||
			target.closest(".ai-chat-staged-row") ||
			target.closest(".ai-chat-input") ||
			target.closest(".auto-notch-body") ||
			target.closest(".clipboard-list") ||
			target.closest(".clipboard-search-input") ||
			target.closest(".translator-notch-content") ||
			target.closest(".converter-notch-content") ||
			target.closest(".notification-notch-body") ||
			target.closest(".notif-scroll-body") ||
			target.closest(".notif-inbox-list")
		) {
			return;
		}

		const now = Date.now();
		if (now - lastScrollTime.current < 250) return;

		// Use absolute values to detect horizontal swipe gestures on trackpad
		const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
		if (Math.abs(delta) < 5) return; // Ignore tiny movements

		if (cycleNotchPanelMode(delta > 0 ? 1 : -1)) lastScrollTime.current = now;
	};

	function panelAvailable(panel: NotchPanel) {
		if (panel === "command-center") return !showFixedWingsRef.current;
		if (panel === "calendar") return settingsCalendarEnabled;
		if (panel === "prayer") return settingsPrayerEnabled;
		if (panel === "tasks") return tasksConfig.enabled;
		if (panel === "ai-chat") return aiChatConfig.enabled;
		if (panel === "automations") return settingsAutomationsEnabled;
		if (panel === "clipboard") return settingsClipboardEnabled;
		return true;
	}

	// Wheel and swipe navigate panels, even from a collapsed live activity.
	// Music and shelf remain entry points through their activity affordances.
	const cycleNotchPanelMode = (direction: 1 | -1) => {
		if (
			notificationBannerOpenRef.current ||
			notchPanelMode === "translator" ||
			notchPanelMode === "converter" ||
			notchPanelMode === "voice"
		) {
			return false;
		}
		const panels = NOTCH_PANELS.filter(panelAvailable);
		const currentIndex = panels.indexOf(notchPanelMode as NotchPanel);
		const nextMode = currentIndex === -1
			? openingPanel()
			: panels[(currentIndex + direction + panels.length) % panels.length];
		setIsOpen(true);
		setNotchPanelMode(nextMode);
		return true;
	};

	// Arrows and wheel both stay within panels once one is open.
	const cyclePanel = (direction: 1 | -1) => {
		const panels = NOTCH_PANELS.filter(panelAvailable);
		const index = panels.indexOf(notchPanelMode as NotchPanel);
		if (index === -1 || panels.length < 2) return;
		setNotchPanelMode(panels[(index + direction + panels.length) % panels.length]);
	};

	// Timer state
	const [timerSeconds, setTimerSeconds] = useState(0);
	const [isTimerRunning, setIsTimerRunning] = useState(false);
	const [isTimerFinished, setIsTimerFinished] = useState(false);
	const [isEditingTimer, setIsEditingTimer] = useState(false);
	const [timerEditDigits, setTimerEditDigits] = useState("");
	const [lastDurationSeconds, setLastDurationSeconds] = useState(() => {
		const stored = parseInt(localStorage.getItem("zenith-timer-last-duration") || "", 10);
		return Number.isFinite(stored) && stored > 0 ? stored : 25 * 60;
	});
	const timerInputRef = useRef<HTMLInputElement>(null);
	const timerEditActiveRef = useRef(false);
	const timerIntervalRef = useRef<ReturnType<typeof setInterval> | null>(null);
	const prevTimerFinishedRef = useRef(false);

	const formatTimerTime = (totalSeconds: number) => {
		const mins = Math.floor(Math.abs(totalSeconds) / 60);
		const secs = Math.abs(totalSeconds) % 60;
		return `${mins}:${secs.toString().padStart(2, "0")}`;
	};

	const startTimer = (seconds: number) => {
		// Unlock audio here (user gesture) so the completion chime can play later.
		getTimerChimeCtx();
		timerEditActiveRef.current = false;
		setIsEditingTimer(false);
		setTimerSeconds(seconds);
		setLastDurationSeconds(seconds);
		localStorage.setItem("zenith-timer-last-duration", String(seconds));
		setIsTimerRunning(true);
		setIsTimerFinished(false);
	};

	const resetTimer = () => {
		timerEditActiveRef.current = false;
		setIsEditingTimer(false);
		setIsTimerRunning(false);
		setTimerSeconds(0);
		setIsTimerFinished(false);
	};

	// Idle/finished play restarts the last duration; paused play resumes.
	const handlePrimaryTimerAction = () => {
		if (isEditingTimer) {
			commitTimerEdit(true);
		} else if (isTimerRunning) {
			setIsTimerRunning(false);
		} else if (timerSeconds > 0) {
			getTimerChimeCtx();
			setIsTimerRunning(true);
		} else {
			startTimer(lastDurationSeconds);
		}
	};

	// Clicking the big time turns it into a masked editor. Digits fill from the
	// right, so the colon never has to be typed.
	const beginTimerEdit = () => {
		if (isTimerRunning || isEditingTimer) return;
		if (isTimerFinished) resetTimer();
		const base = timerSeconds > 0 ? timerSeconds : lastDurationSeconds;
		setTimerEditDigits(timerSecondsToDigits(base));
		timerEditActiveRef.current = true;
		setIsEditingTimer(true);
	};

	const commitTimerEdit = (start: boolean) => {
		if (!timerEditActiveRef.current) return;
		timerEditActiveRef.current = false;
		setIsEditingTimer(false);
		const total = timerDigitsToSeconds(timerEditDigits);
		if (total === null) return;
		const base = timerSeconds > 0 ? timerSeconds : lastDurationSeconds;
		// A tap that changes nothing (e.g. paused timer) must not reset the state.
		if (!start && total === base) return;
		localStorage.setItem("zenith-timer-last-duration", String(total));
		setLastDurationSeconds(total);
		setTimerSeconds(start ? total : 0);
		setIsTimerRunning(start);
		setIsTimerFinished(false);
		if (start) getTimerChimeCtx();
	};

	useEffect(() => {
		if (!isEditingTimer) return;
		invoke("set_notch_keyboard_focus", { focused: true }).catch(() => {});
		timerInputRef.current?.focus();
		timerInputRef.current?.select();
		return () => {
			invoke("set_notch_keyboard_focus", { focused: false }).catch(() => {});
		};
	}, [isEditingTimer]);

	const timerEditValid = timerDigitsToSeconds(timerEditDigits) !== null;

	const timerState: "idle" | "running" | "paused" | "finished" = isEditingTimer
		? "idle"
		: isTimerFinished
			? "finished"
			: isTimerRunning
				? "running"
				: timerSeconds > 0
					? "paused"
					: "idle";
	const timerDisplaySeconds =
		timerSeconds > 0 || isTimerFinished ? timerSeconds : lastDurationSeconds;
	const primaryTimerLabel = isTimerRunning
		? nu.timerPause
		: timerSeconds > 0
			? nu.timerResume
			: isTimerFinished
				? nu.timerRestart
				: nu.timerStart;
	const timerEndTime =
		timerSeconds > 0 && !isTimerFinished
			? new Date(Date.now() + timerSeconds * 1000).toLocaleTimeString(lang === "ar" ? "ar-EG" : "en-US", {
					hour: "2-digit",
					minute: "2-digit",
					hour12: !timeFormat24h
				})
			: null;

	// Split the display time into individual flip-clock digits. Keys are counted
	// from the right so existing digits keep their identity when minutes grow
	// from two digits to three. While editing, the same clock renders the digits
	// being typed so the layout never changes.
	const clockText = isEditingTimer
		? formatTimerDigits(timerEditDigits)
		: formatTimerTime(timerDisplaySeconds);
	const [clockMinutesText, clockSecondsText] = clockText.split(":");
	const clockMinutesPadded = clockMinutesText.padStart(2, "0");
	const clockCompact = clockMinutesPadded.length > 2;
	const minuteDigitItems = clockMinutesPadded
		.split("")
		.map((digit, i, arr) => ({ digit, key: `m${arr.length - i}` }));
	const secondDigitItems = clockSecondsText
		.split("")
		.map((digit, i, arr) => ({ digit, key: `s${arr.length - i}` }));

	useEffect(() => {
		if (isTimerRunning && timerSeconds > 0) {
			timerIntervalRef.current = setInterval(() => {
				setTimerSeconds((s) => s - 1);
			}, 1000);
		} else if (isTimerRunning && timerSeconds === 0) {
			setIsTimerRunning(false);
			setIsTimerFinished(true);
		}
		return () => {
			if (timerIntervalRef.current) clearInterval(timerIntervalRef.current);
		};
	}, [isTimerRunning, timerSeconds === 0]);

	// Completion moment: chime once and reveal the notch in peek mode.
	useEffect(() => {
		if (isTimerFinished && !prevTimerFinishedRef.current) {
			if (settingsTimerSoundEnabled) playTimerChime();
			if (notchMode === "peek") triggerEventPeek(6000);
		}
		prevTimerFinishedRef.current = isTimerFinished;
	}, [isTimerFinished, settingsTimerSoundEnabled, notchMode, triggerEventPeek]);

	const lastTrackRef = useRef<string | null>(null);
	const lastPlayingRef = useRef<boolean>(false);
	const [musicActivityVisible, setMusicActivityVisible] = useState(false);

	// Keep a paused media session visible briefly so it can be resumed, then
	// clear its compact activity even if Windows retains the media session.
	useEffect(() => {
		if (!settingsMusicModeEnabled || !mediaInfo.has_media) {
			setMusicActivityVisible(false);
			return;
		}
		setMusicActivityVisible(true);
		if (isPlaying) return;
		const timeout = window.setTimeout(() => setMusicActivityVisible(false), 5000);
		return () => window.clearTimeout(timeout);
	}, [settingsMusicModeEnabled, mediaInfo.has_media, isPlaying]);

	// Like the Dynamic Island, the collapsed notch shows one live activity at a
	// time. Music fades a few seconds after playback stops. A set timer
	// (running, paused or just finished) takes the pill, and music then moves to
	// its own bubble beside it.
	const timerActive = timerSeconds > 0 || isTimerFinished;
	const peekMuted = notchMode === "peek" && !isHovered;
	const musicActivity =
		!peekMuted &&
		settingsMusicModeEnabled &&
		settingsMusicCompactNotch &&
		mediaInfo.has_media &&
		musicActivityVisible;
	const collapsedMode = musicActivity && !timerActive ? "music" : "status";
	const showMusicBubble = musicActivity && timerActive && !isOpen && isVisible && !isHidden && !showAthanBanner && !showNotificationBanner;
	const showShelfBubble =
		(shelfItems.length > 0 || Boolean(lanDropSession) || Boolean(onlineShareResult)) &&
		!isOpen &&
		isVisible &&
		!isHidden &&
		!showAthanBanner &&
		!showNotificationBanner;
	restingModeRef.current = collapsedMode;
	notchPanelModeRef.current = notchPanelMode;

	const wasAthanBannerVisibleRef = useRef(false);
	useEffect(() => {
		if (!wasAthanBannerVisibleRef.current && showAthanBanner) {
			setIsOpen(true);
			triggerEventPeek(15000);
		}
		if (wasAthanBannerVisibleRef.current && !showAthanBanner) {
			setIsOpen(false);
			setNotchPanelMode(collapsedMode);
		}
		wasAthanBannerVisibleRef.current = showAthanBanner;
	}, [showAthanBanner, collapsedMode, triggerEventPeek]);

	// A click opens the last-used panel when memory is enabled, otherwise the
	// selected default. The controls panel is always available as a fallback.
	const openingPanel = (): NotchPanel => {
		const preferred = rememberPanelEnabled ? lastPanel ?? defaultPanel : defaultPanel;
		return panelAvailable(preferred) ? preferred : NOTCH_PANELS.find(panelAvailable) ?? "command-center";
	};

	// Expands the notch into a panel, or into an activity's own view.
	const openNotch = (view: NotchPanel | "music" | "shelf") => {
		if (
			notificationBannerOpenRef.current ||
			notchPanelMode === "translator" ||
			notchPanelMode === "converter" ||
			notchPanelMode === "voice"
		) {
			return;
		}
		setIsOpen(true);
		setNotchPanelMode(view);
	};

	const rememberPanel = (panel: NotchPanel) => {
		if (panel === lastPanel) return;
		setLastPanel(panel);
		localStorage.setItem("zenith-notch-last-panel", panel);
		invoke("save_setting", { key: "zenith-notch-last-panel", value: panel }).catch(console.error);
	};
	rememberPanelRef.current = rememberPanel;

	// Called by views that take typed input; see releaseNotchHover.
	const setNotchPinned = useCallback((pinned: boolean) => {
		notchPinnedRef.current = pinned;
		if (!pinned && releaseDeferredRef.current) {
			releaseDeferredRef.current = false;
			releaseNotchHover();
		}
		// releaseNotchHover only touches refs and state setters.
		// eslint-disable-next-line react-hooks/exhaustive-deps
	}, []);

	// In peek mode, briefly show the notch when a new track starts or playback
	// resumes. The notch itself never switches views for media; the collapsed
	// pill follows the live-activity rule below.
	useEffect(() => {
		const isNewTrackWhilePlaying = mediaInfo.title !== lastTrackRef.current && isPlaying;
		const justStartedPlaying = isPlaying && !lastPlayingRef.current;

		// Peek notch on media events (play start or track change)
		if (notchMode === "peek" && (isNewTrackWhilePlaying || justStartedPlaying)) {
			triggerEventPeek(3000);
		}

		lastTrackRef.current = mediaInfo.title;
		lastPlayingRef.current = isPlaying;
	}, [isPlaying, mediaInfo.title, notchMode, triggerEventPeek]);

	// Reset notch panel mode when calendar setting is disabled
	useEffect(() => {
		if (!settingsCalendarEnabled && notchPanelMode === "calendar") {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [settingsCalendarEnabled, notchPanelMode, isOpen]);

	// Reset notch panel mode when tasks setting is disabled
	useEffect(() => {
		if (!tasksConfig.enabled && notchPanelMode === "tasks") {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [tasksConfig.enabled, notchPanelMode, isOpen]);

	// Reset notch panel mode when AI Chat setting is disabled
	useEffect(() => {
		if (!aiChatConfig.enabled && notchPanelMode === "ai-chat") {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [aiChatConfig.enabled, notchPanelMode, isOpen]);

	useEffect(() => {
		if (!settingsAutomationsEnabled && notchPanelMode === "automations") {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [settingsAutomationsEnabled, notchPanelMode, isOpen]);

	const rememberTasksSubTab = useCallback((tab: TasksSubTab) => {
		setTasksConfig((prev) => ({ ...prev, lastTab: tab }));
		localStorage.setItem("zenith-tasks-last-tab", tab);
		invoke("save_setting", { key: "zenith-tasks-last-tab", value: tab }).catch(() => {});
	}, []);

	// Reset notch panel mode when prayer setting is disabled
	useEffect(() => {
		if (!settingsPrayerEnabled && notchPanelMode === "prayer") {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [settingsPrayerEnabled, notchPanelMode, isOpen]);

	// Leave the music view when music is turned off or the player ends its media
	// session: an open notch falls back to the remembered panel.
	useEffect(() => {
		if (notchPanelMode === "music" && !(settingsMusicModeEnabled && mediaInfo.has_media)) {
			setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
		}
	}, [settingsMusicModeEnabled, mediaInfo.has_media, notchPanelMode, isOpen]);

	// The collapsed notch always shows its current live activity: music while a
	// session exists, the timer (with music in its bubble) once one is set, and
	// the clock otherwise. An open notch is left alone.
	useEffect(() => {
		if (
			isOpen ||
			notificationBannerOpenRef.current ||
			notchTranslationOpenRef.current ||
			notchConverterOpenRef.current ||
			voiceOpenRef.current
		) {
			return;
		}
		if (notchPanelMode !== collapsedMode && notchPanelMode !== "shelf") {
			setNotchPanelMode(collapsedMode);
		}
	}, [collapsedMode, notchPanelMode, isOpen]);

	// Update time
	useEffect(() => {
		const updateTime = () => {
			const now = new Date();
			setTime(
				now.toLocaleTimeString([], {
					hour: "2-digit",
					minute: "2-digit",
					hour12: !timeFormat24h
				})
			);
		};

		updateTime();
		const interval = setInterval(updateTime, 1000);

		return () => {
			clearInterval(interval);
		};
	}, [timeFormat24h]);

	// Battery API
	useEffect(() => {
		interface BrowserBatteryManager extends EventTarget {
			level: number;
			charging: boolean;
		}
		type NavigatorWithBattery = Navigator & {
			getBattery?: () => Promise<BrowserBatteryManager>;
		};
		let battery: BrowserBatteryManager | null = null;
		let cancelled = false;
		let updateBattery: (() => void) | null = null;

		const initBattery = async () => {
			try {
				const getBattery = (navigator as NavigatorWithBattery).getBattery;
				if (!getBattery) return;
				const currentBattery = await getBattery.call(navigator);
				if (cancelled) return;
				battery = currentBattery;

				const onBatteryChange = () => {
					setBatteryLevel(Math.round(currentBattery.level * 100));
					setIsCharging(currentBattery.charging);
				};
				updateBattery = onBatteryChange;

				onBatteryChange();

				currentBattery.addEventListener("levelchange", onBatteryChange);
				currentBattery.addEventListener("chargingchange", onBatteryChange);
			} catch (e) {
				// Battery API not supported
			}
		};

		void initBattery();
		return () => {
			cancelled = true;
			if (battery && updateBattery) {
				battery.removeEventListener("levelchange", updateBattery);
				battery.removeEventListener("chargingchange", updateBattery);
			}
		};
	}, []);

	// Listen for Volume Changes
	useEffect(() => {
		const unlisten = listen<{ volume: number; is_muted: boolean }>("volume-change", (event) => {
			setVolume(event.payload.volume);
			setIsMuted(event.payload.is_muted);
		});
		return () => {
			unlisten.then((fn) => fn());
		};
	}, []);

	// Wi-Fi is a three-state control: Off, on-but-not-connected, Connected.
	// The radio state alone can't tell those apart, so get_wifi_status returns
	// both flags, plus the connected network's name. Returns false so the startup loader knows to retry.
	const refreshWifiStatus = useCallback(async (): Promise<boolean> => {
		try {
			setWifiStatus(await invoke<WifiStatus>("get_wifi_status"));
			return true;
		} catch {
			return false;
		}
	}, []);

	// Seed the Wi-Fi pill at startup. The first call can fail while the WLAN
	// service is still coming up, so retry instead of leaving the pill stuck on
	// its default.
	useEffect(() => {
		let cancelled = false;
		let retryTimer: ReturnType<typeof setTimeout> | undefined;
		const initializeWifiStatus = async (attempt: number) => {
			const loaded = await refreshWifiStatus();
			if (!loaded && !cancelled && attempt < 3) {
				retryTimer = setTimeout(() => void initializeWifiStatus(attempt + 1), (attempt + 1) * 1000);
			}
		};
		void initializeWifiStatus(0);
		return () => {
			cancelled = true;
			if (retryTimer) clearTimeout(retryTimer);
		};
	}, [refreshWifiStatus]);

	// Connected Bluetooth devices for the tile, refreshed whenever the backend
	// reports a device connecting, disconnecting, pairing or being removed.
	useEffect(() => {
		if (!bluetoothEnabled) {
			setBtConnectedNames([]);
			return;
		}
		const refresh = () =>
			invoke<{ name: string; connected: boolean }[]>("bluetooth_list_devices")
				.then((devices) =>
					setBtConnectedNames(devices.filter((d) => d.connected).map((d) => d.name))
				)
				.catch(() => {});
		let debounce: ReturnType<typeof setTimeout> | undefined;
		void refresh();
		const unlisten = listen("bluetooth-changed", () => {
			clearTimeout(debounce);
			debounce = setTimeout(() => void refresh(), 400);
		});
		return () => {
			clearTimeout(debounce);
			unlisten.then((f) => f());
		};
	}, [bluetoothEnabled]);

	// The backend reports connection changes and finished scans as they
	// happen, so the pill follows without waiting for the next poll.
	useEffect(() => {
		let debounce: ReturnType<typeof setTimeout> | undefined;
		const unlisten = listen("wifi-changed", () => {
			clearTimeout(debounce);
			debounce = setTimeout(() => void refreshWifiStatus(), 300);
		});
		return () => {
			clearTimeout(debounce);
			unlisten.then((f) => f());
		};
	}, [refreshWifiStatus]);

	const refreshBluetoothState = useCallback(async () => {
		if (bluetoothTogglingRef.current) return;
		try {
			const enabled = await invoke<boolean>("get_bluetooth_state");
			if (!bluetoothTogglingRef.current) {
				setBluetoothEnabled(enabled);
			}
		} catch {
			// Keep current state if the radio query times out or fails.
		}
	}, []);

	// Load bluetooth/volume/brightness state on mount
	useEffect(() => {
		void refreshBluetoothState();
		invoke<boolean>("get_battery_saver_state")
			.then(setBatterySaverEnabled)
			.catch(() => {});
		invoke<{ volume: number; is_muted: boolean }>("get_volume_state")
			.then((state) => {
				setVolume(state.volume);
				setIsMuted(state.is_muted);
			})
			.catch(() => {});
		invoke<number>("get_brightness")
			.then(setCurrentBrightness)
			.catch(() => {});

		// Poll battery saver state every 5s (since we can't listen for changes)
		const interval = setInterval(() => {
			invoke<boolean>("get_battery_saver_state")
				.then(setBatterySaverEnabled)
				.catch(() => {});
		}, 5000);
		return () => clearInterval(interval);
	}, [refreshBluetoothState]);

	// Refresh Wi-Fi status while the command center is open so changes made
	// outside Zenith (keyboard toggle, Windows quick settings) show up.
	useEffect(() => {
		if (notchPanelMode !== "command-center") return;
		void refreshWifiStatus();
		const interval = setInterval(() => void refreshWifiStatus(), 5000);
		return () => clearInterval(interval);
	}, [notchPanelMode, refreshWifiStatus]);

	// Refresh Bluetooth radio state while the command center or Bluetooth panel is open.
	useEffect(() => {
		if (notchPanelMode !== "command-center" && notchPanelMode !== "bluetooth") return;
		void refreshBluetoothState();
		const interval = setInterval(() => void refreshBluetoothState(), 5000);
		return () => clearInterval(interval);
	}, [notchPanelMode, refreshBluetoothState]);

	// Poll system metrics for status widgets
	useEffect(() => {
		const fetchMetrics = () => {
			invoke<number>("get_cpu_usage")
				.then(setCpuUsage)
				.catch((e) => console.warn("CPU:", e));
			invoke<number>("get_ram_usage")
				.then(setRamUsage)
				.catch((e) => console.warn("RAM:", e));
			invoke<number>("get_disk_space")
				.then(setDiskSpace)
				.catch((e) => console.warn("Disk:", e));
			invoke<[number, number]>("get_network_speed")
				.then(([up, down]) => {
					setNetUpSpeed(up);
					setNetDownSpeed(down);
				})
				.catch(() => {});
		};
		fetchMetrics();
		const interval = setInterval(fetchMetrics, 3000);
		return () => clearInterval(interval);
	}, []);

	// Listen for brightness changes
	useEffect(() => {
		const unlisten = listen<{ brightness: number }>("brightness-change", (event) => {
			setCurrentBrightness(event.payload.brightness);
		});
		return () => {
			unlisten.then((fn) => fn());
		};
	}, []);

	// Native Windows Media Controls - Listen for updates from background worker
	useEffect(() => {
		const unlisten = listen<MediaInfo>("media-update", (event) => {
			const info = event.payload;
			if (!info) return;

			// Ignore Zenith's internal sounds (e.g. Athan audio from webview)
			const titleLower = (info.title || "").toLowerCase();
			const artistLower = (info.artist || "").toLowerCase();
			if (titleLower.includes("zenith") || titleLower.includes("athan") || artistLower.includes("zenith")) {
				return;
			}

			setMediaInfo((prev) => {
				// Find if artwork changed by checking the first element
				const prevArt = prev.artwork?.[0];
				const nextArt = info.artwork?.[0];
				const artChanged = prevArt !== nextArt;

				if (
					prev.title === info.title &&
					prev.artist === info.artist &&
					prev.is_playing === info.is_playing &&
					prev.has_media === info.has_media &&
					!artChanged &&
					prev.position_ms === info.position_ms &&
					prev.duration_ms === info.duration_ms
				) {
					return prev;
				}

				// Update playing state separately for the hook triggers
				setIsPlaying(info.is_playing);

				if (info.artwork && info.artwork.length > 0) {
					const newArt = info.artwork[0];
					setAlbumArtUrl((prev) => {
						if (prev !== newArt) {
							setAlbumArtKey((k) => k + 1);
							return newArt;
						}
						return prev;
					});
				} else {
					setAlbumArtUrl(null);
				}

				return info;
			});
		});

		return () => {
			unlisten.then((fn) => fn());
		};
	}, []);

	// Media controls via Tauri commands
	/* Unused saveAndBroadcast removed to fix TS build error */
	const togglePlayPause = useCallback(async () => {
		try {
			await invoke("media_play_pause");
			setIsPlaying(!isPlaying);
		} catch (e) {
			console.error("Failed to toggle play/pause:", e);
		}
	}, [isPlaying]);

	const skipNext = useCallback(async () => {
		try {
			await invoke("media_next");
		} catch (e) {
			console.error("Failed to skip next:", e);
		}
	}, []);

	const skipPrevious = useCallback(async () => {
		try {
			await invoke("media_previous");
		} catch (e) {
			console.error("Failed to skip previous:", e);
		}
	}, []);

	// Slide-push animation for prev/next buttons
	const prevFront = useAnimation();
	const prevBack = useAnimation();
	const nextFront = useAnimation();
	const nextBack = useAnimation();

	const animatePrev = useCallback(async () => {
		prevFront.set({ x: 0 });
		prevBack.set({ x: 30 });
		prevFront.start({ x: -30, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		await prevBack.start({ x: 0, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		skipPrevious();
	}, [skipPrevious, prevFront, prevBack]);

	const animateNext = useCallback(async () => {
		nextFront.set({ x: 0 });
		nextBack.set({ x: -30 });
		nextFront.start({ x: 30, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		await nextBack.start({ x: 0, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		skipNext();
	}, [skipNext, nextFront, nextBack]);

	const sendVolume = useTrailingThrottle((newVol: number) => {
		invoke("set_volume", { volume: newVol }).catch(() => {});
	}, 50);

	const handleVolumeChange = useCallback(
		(newVol: number) => {
			setVolume(newVol);
			// set_volume unmutes for any non-zero level.
			setIsMuted(newVol === 0);
			sendVolume(newVol);
		},
		[sendVolume]
	);

	// WiFi toggle
	const toggleWifi = useCallback(async () => {
		const previous = wifiStatus;
		const newState = !(previous?.enabled ?? false);
		setWifiStatus({
			enabled: newState,
			connected: newState ? (previous?.connected ?? false) : false,
			ssid: newState ? (previous?.ssid ?? null) : null
		});
		try {
			await invoke("set_wifi_state", { enabled: newState });
			// The radio and association take a moment to settle.
			setTimeout(() => void refreshWifiStatus(), 800);
		} catch (e) {
			setWifiStatus(previous);
			console.error("Failed to toggle WiFi:", e);
		}
	}, [wifiStatus, refreshWifiStatus]);

	// Bluetooth toggle
	const toggleBluetooth = useCallback(async () => {
		if (bluetoothTogglingRef.current) return;
		bluetoothTogglingRef.current = true;
		setBluetoothBusy(true);
		const previous = bluetoothEnabled;
		const newState = !previous;
		setBluetoothEnabled(newState);
		let succeeded = false;
		try {
			await invoke("set_bluetooth_state", { enabled: newState });
			succeeded = true;
		} catch (e) {
			setBluetoothEnabled(previous);
			console.error("Failed to toggle Bluetooth:", e);
		} finally {
			bluetoothTogglingRef.current = false;
			setBluetoothBusy(false);
			if (succeeded) {
				setTimeout(() => void refreshBluetoothState(), 800);
			} else {
				void refreshBluetoothState();
			}
		}
	}, [bluetoothEnabled, refreshBluetoothState]);

	// The notch never takes focus, and native `title` tooltips only show for an
	// active window, so the status widgets draw their own. A tooltip opens
	// after a tooltip-like delay, by which time the battery details fetched on
	// enter are in. Under the status strip it hangs below the pill; once the
	// notch is open the pill is the tall panel, so it sits beside the pill on
	// the widget's side instead, level with the widget.
	const showStatusTooltip = useCallback(
		(id: string, widget: HTMLElement) => {
			if (statusTooltipTimerRef.current) clearTimeout(statusTooltipTimerRef.current);
			statusTooltipTimerRef.current = setTimeout(() => {
				const pill = notchRef.current?.getBoundingClientRect();
				const own = widget.getBoundingClientRect();
				// Client rects are zoomed by the notch scale; offsets are not.
				if (!pill) {
					setStatusTooltip({ id, side: "below", offset: 8 });
				} else if (!isOpen) {
					const gap = (pill.bottom - own.bottom) / scale;
					setStatusTooltip({ id, side: "below", offset: Math.max(0, gap) + 8 });
				} else if (own.left + own.width / 2 >= pill.left + pill.width / 2) {
					const gap = (pill.right - own.right) / scale;
					setStatusTooltip({ id, side: "right", offset: Math.max(0, gap) + 10 });
				} else {
					const gap = (own.left - pill.left) / scale;
					setStatusTooltip({ id, side: "left", offset: Math.max(0, gap) + 10 });
				}
			}, 400);
		},
		[scale, isOpen]
	);

	const hideStatusTooltip = useCallback(() => {
		if (statusTooltipTimerRef.current) clearTimeout(statusTooltipTimerRef.current);
		statusTooltipTimerRef.current = null;
		setStatusTooltip(null);
	}, []);

	// Widgets unmount when the notch collapses, without a mouse leave, and an
	// open card is placed for the notch's shape when it opened.
	useEffect(() => {
		hideStatusTooltip();
	}, [isHovered, isOpen, hideStatusTooltip]);

	// Both sides of the status strip get equal width around the centered
	// clock, so the notch must fit the clock plus twice the wider side. Widget
	// widths vary (network speed especially), so they are measured rather than
	// counted. The width only grows during a hover, so a live label getting
	// shorter doesn't make the notch jitter. Layout widths are unaffected by
	// the notch scale.
	useLayoutEffect(() => {
		if (!isHovered || notchPanelMode !== "status") {
			if (statusFitWidth !== 0) setStatusFitWidth(0);
			return;
		}
		// offsetWidth, not scrollWidth: an open tooltip card overflows its
		// widget and must not widen the notch.
		const side = Math.max(
			leftWidgetsRef.current?.offsetWidth ?? 0,
			rightWidgetsRef.current?.offsetWidth ?? 0
		);
		const clock = timeCenterRef.current?.offsetWidth ?? 0;
		// The pill's 12px padding on each side, and a 10px gap to the clock.
		const needed = Math.ceil(clock + 2 * (side + 10) + 24);
		if (side > 0 && needed > statusFitWidth) setStatusFitWidth(needed);
	}, [
		isHovered,
		notchPanelMode,
		statusWidgets,
		cpuUsage,
		ramUsage,
		diskSpace,
		netUpSpeed,
		netDownSpeed,
		temperature,
		batteryLevel,
		time,
		lang,
		statusFitWidth
	]);

	const refreshBatteryDetails = useCallback(() => {
		invoke<BatteryDetails>("get_battery_details")
			.then(setBatteryDetails)
			.catch((err) => console.error("Failed to read battery details:", err));
	}, []);

	// Battery Saver - opens settings (no public API to toggle without admin)
	const openBatterySaverSettings = useCallback(async () => {
		try {
			await invoke("open_battery_saver_settings");
		} catch (e) {
			console.error("Failed to open Battery Saver settings:", e);
		}
	}, []);

	const [keepAwakeEnabled, setKeepAwakeEnabled] = useState(false);

	useEffect(() => {
		refreshBatteryDetails();
		invoke<boolean>("get_keep_awake_state")
			.then(setKeepAwakeEnabled)
			.catch(() => {});
	}, [refreshBatteryDetails]);

	const toggleKeepAwake = useCallback(async () => {
		try {
			const next = await invoke<boolean>("set_keep_awake_state", {
				enabled: !keepAwakeEnabled
			});
			setKeepAwakeEnabled(next);
		} catch (e) {
			console.error("Failed to toggle Keep Awake:", e);
		}
	}, [keepAwakeEnabled]);

	// Brightness change with throttling
	const sendBrightness = useTrailingThrottle((newVal: number) => {
		invoke("set_brightness", { brightness: newVal }).catch(() => {});
	}, 50);

	const handleBrightnessChange = useCallback(
		(newVal: number) => {
			setCurrentBrightness(newVal);
			sendBrightness(newVal);
		},
		[sendBrightness]
	);

	// Open system tray (unhide taskbar and invoke Win+B)
	const openSystemTray = useCallback(async (e: React.MouseEvent) => {
		e.stopPropagation();
		try {
			await invoke("open_system_tray");
		} catch (e) {
			console.error("Failed to open system tray:", e);
		}
	}, []);

	const openSettingsWindow = useCallback(async () => {
		try {
			await invoke("open_settings_window");
		} catch (e) {
			console.error("Failed to open settings window:", e);
		}
	}, []);

	// Right-click opens the tile's own view, the same as its › button.
	const handleWifiRightClick = useCallback((e: React.MouseEvent) => {
		e.preventDefault();
		e.stopPropagation();
		setNotchPanelMode("wifi");
	}, []);

	const toggleDockModeSetting = useCallback(
		async (e: React.MouseEvent) => {
			e.stopPropagation();
			const nextMode = dockMode === "fixed" ? "smart" : dockMode === "smart" ? "peek" : "fixed";
			setDockMode(nextMode);
			localStorage.setItem("zenith-dock-mode", nextMode);
			invoke("save_setting", { key: "zenith-dock-mode", value: nextMode }).catch(console.error);
			try {
				await invoke("change_dock_mode", { mode: nextMode });
			} catch (err) {
				console.error("Failed to change dock mode:", err);
			}
		},
		[dockMode]
	);

	const toggleNotchModeSetting = useCallback(
		(e: React.MouseEvent) => {
			e.stopPropagation();
			const nextMode =
				notchMode === "fixed"
					? "smart"
					: notchMode === "smart"
						? "work"
						: notchMode === "work"
							? "peek"
							: "fixed";
			setNotchMode(nextMode);
			localStorage.setItem("zenith-notch-mode", nextMode);
			invoke("save_setting", { key: "zenith-notch-mode", value: nextMode }).catch(console.error);
		},
		[notchMode]
	);

	const handleBluetoothRightClick = useCallback((e: React.MouseEvent) => {
		e.preventDefault();
		e.stopPropagation();
		setNotchPanelMode("bluetooth");
	}, []);

	const toggleCalendarMode = (e: React.MouseEvent) => {
		e.stopPropagation();
		if (isTimerFinished) {
			resetTimer();
			return;
		}
		// The time is part of the notch: a click opens it like anywhere else.
		// Once open, it is a shortcut to the calendar.
		if (!isOpen) {
			openNotch(openingPanel());
		} else if (settingsCalendarEnabled) {
			setNotchPanelMode("calendar");
		}
	};

	// Where a status tooltip card sits and how it slides in, by placement.
	const statusTooltipMotion = (side: "below" | "left" | "right", offset: number) => {
		if (side === "below") {
			return {
				style: { top: `calc(100% + ${offset}px)`, left: "50%" },
				hidden: { opacity: 0, x: "-50%", y: -4 },
				shown: { opacity: 1, x: "-50%", y: 0 }
			};
		}
		// Top-aligned with the widget rather than centered on it: the widgets
		// sit near the top of the screen, which would cut a centered card off.
		const nudge = side === "right" ? -4 : 4;
		return {
			style: { top: -8, [side === "right" ? "left" : "right"]: `calc(100% + ${offset}px)` },
			hidden: { opacity: 0, x: nudge, y: 0 },
			shown: { opacity: 1, x: 0, y: 0 }
		};
	};

	// A status widget with its tooltip card, which hangs outside the pill.
	const statusWidget = (
		id: string,
		tooltip: string,
		content: React.ReactNode,
		onEnter?: () => void
	) => (
		<div
			className="passive-feature"
			key={id}
			onMouseEnter={(e) => {
				onEnter?.();
				showStatusTooltip(id, e.currentTarget);
			}}
			onMouseLeave={hideStatusTooltip}
		>
			{content}
			<AnimatePresence>
				{statusTooltip?.id === id &&
					(() => {
						const placed = statusTooltipMotion(statusTooltip.side, statusTooltip.offset);
						return (
							<motion.div
								className="status-tooltip"
								style={placed.style}
								initial={placed.hidden}
								animate={placed.shown}
								exit={placed.hidden}
								transition={{ duration: 0.15 }}
							>
								{tooltip}
							</motion.div>
						);
					})()}
			</AnimatePresence>
		</div>
	);

	// Render a status widget by ID
	const renderStatusWidget = (id: string) => {
		switch (id) {
			case "weather": {
				if (!settingsWeatherEnabled || temperature === null) return null;
				const localizedCondition = t.weather.codes[weatherCondition] ?? weatherCondition;
				return statusWidget(
					"weather",
					cityName ? `${localizedCondition} — ${cityName}` : localizedCondition,
					<>
						<WeatherIcon size={12} strokeWidth={2.2} />
						<span className="label">
							{temperature}°{tempUnit === "fahrenheit" ? "F" : "C"}
						</span>
					</>
				);
			}
			case "battery":
				return statusWidget(
					"battery",
					batteryTooltip(
						batteryDetails,
						{ level: batteryLevel, charging: isCharging },
						batterySaverEnabled,
						lang
					),
					<>
						<BatteryIcon
							charging={isCharging}
							level={batteryLevel}
							threshold={lowBatteryThreshold}
						/>
						<span className="label">{batteryLevel}%</span>
					</>,
					refreshBatteryDetails
				);
			case "cpu":
				return statusWidget(
					"cpu",
					nu.statusTooltips.cpu,
					<>
						<Cpu size={12} strokeWidth={2} />
						<span className="label">{cpuUsage}%</span>
					</>
				);
			case "ram":
				return statusWidget(
					"ram",
					nu.statusTooltips.ram,
					<>
						<MemoryStick size={12} strokeWidth={2} />
						<span className="label">{Math.round(ramUsage)}%</span>
					</>
				);
			case "disk":
				return statusWidget(
					"disk",
					nu.statusTooltips.disk,
					<>
						<HardDrive size={12} strokeWidth={2} />
						<span className="label">{diskSpace}GB</span>
					</>
				);
			case "net":
				return statusWidget(
					"net",
					nu.statusTooltips.net,
					<>
						<ArrowUpDown size={12} strokeWidth={2} />
						<span className="label">
							↑{formatBytes(netUpSpeed)} ↓{formatBytes(netDownSpeed)}
						</span>
					</>
				);
			default:
				return null;
		}
	};

	const formatBytes = (bytes: number) => {
		if (bytes < 1024) return `${bytes}B`;
		if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)}K`;
		return `${(bytes / (1024 * 1024)).toFixed(1)}M`;
	};

	// Music mode shows any time we have media info (playing or paused) and music mode setting is enabled
	const isMusicMode = mediaInfo.has_media && notchPanelMode === "music" && settingsMusicModeEnabled;
	// A media session remains reachable on hover after its activity fades, or
	// whenever the compact music display is disabled.
	const showMusicOnStatusHover =
		!isOpen && isHovered && notchPanelMode === "status" && settingsMusicModeEnabled &&
		mediaInfo.has_media && (!musicActivityVisible || !settingsMusicCompactNotch);
	const showCompactMusicIcons = isMusicMode || showMusicOnStatusHover;

	const [clipboardPulse, setClipboardPulse] = useState<ClipboardPulseEvent | null>(null);
	useEffect(() => {
		setClipboardPulseOpen(Boolean(clipboardPulse));
	}, [clipboardPulse]);
	const [ocrBusy, setOcrBusy] = useState(false);
	const [meetingState, setMeetingState] = useState<MeetingContextState | null>(null);
	const [meetingRecording, setMeetingRecording] = useState(false);

	useEffect(() => {
		if (!clipboardPulse || isHovered || isNotchHovered) return;
		const delay =
			notchMode === "work" ? 1000 : clipboardPulse.kind === "foreign-text" ? 3000 : 7000;
		const timer = window.setTimeout(() => {
			setClipboardPulse(null);
		}, delay);
		return () => window.clearTimeout(timer);
	}, [clipboardPulse, isHovered, isNotchHovered, notchMode]);

	useEffect(() => {
		if (windowLabel !== "main") return;
		void invoke<MeetingContextState>("context_get_meeting_state")
			.then((s) => {
				if (s?.active) setMeetingState(s);
			})
			.catch(() => {});

		const unsubs = [
			listen<MeetingContextState>("context-meeting-state", (e) => {
				setMeetingState(e.payload);
			}),
			listen<ClipboardPulseEvent>("context-clipboard-pulse", (e) => {
				if (!e.payload) return;
				setClipboardPulse(e.payload);
				if (notchMode === "peek" || notchMode === "smart" || notchMode === "work") {
					triggerEventPeek(
						notchMode === "work"
							? 1000
							: e.payload.kind === "foreign-text"
								? 3000
								: 7000
					);
				}
			})
		];
		return () => {
			unsubs.forEach((p) => p.then((f) => f()));
		};
	}, [windowLabel, notchMode, triggerEventPeek]);

	const handleToggleMeetingMute = useCallback(async () => {
		try {
			const muted = await invoke<boolean>("context_toggle_mic_mute");
			setMeetingState((prev) => (prev ? { ...prev, mic_muted: muted } : prev));
		} catch {
			/* ignore */
		}
	}, []);

	const handleToggleMeetingRecord = useCallback(async () => {
		if (meetingRecording) {
			setMeetingRecording(false);
			try {
				const transcript = await invoke<string>("voice_stop_recording");
				const clean = transcript.trim();
				if (clean) {
					const prompt =
						lang === "ar"
							? `لخّص نقاط هذا الاجتماع بشكل مرتب ومختصر:\n\n${clean}`
							: `Summarize the key points and action items from this meeting:\n\n${clean}`;
					setPendingAiText(prompt);
					setIsOpen(true);
					setNotchPanelMode("ai-chat");
				}
			} catch {
				/* ignore */
			}
		} else {
			try {
				await invoke("voice_start_recording", { target: "ai-chat" });
				setMeetingRecording(true);
			} catch {
				setMeetingRecording(false);
			}
		}
	}, [meetingRecording, lang]);

	const handlePulseTranslate = useCallback(() => {
		if (!clipboardPulse) return;
		void invoke("clipboard_translate_item", { id: clipboardPulse.id }).catch(() => {});
		setClipboardPulse(null);
	}, [clipboardPulse]);

	const handlePulseOcr = useCallback(async () => {
		if (!clipboardPulse?.image_path || ocrBusy) return;
		setOcrBusy(true);
		try {
			const text = await invoke<string>("context_ocr_image", {
				path: clipboardPulse.image_path
			});
			await writeText(text);
			showShelfNotice(nu.contextOcrCopied);
			setClipboardPulse(null);
		} catch {
			showShelfNotice(nu.contextOcrEmpty);
		} finally {
			setOcrBusy(false);
		}
	}, [clipboardPulse, ocrBusy, nu.contextOcrCopied, nu.contextOcrEmpty]);

	const handlePulseConvert = useCallback(() => {
		if (!clipboardPulse?.image_path) return;
		void invoke("context_convert_image", { path: clipboardPulse.image_path }).catch(() => {});
		setClipboardPulse(null);
	}, [clipboardPulse]);

	const handlePulseSummarize = useCallback(() => {
		if (!clipboardPulse?.text) return;
		const prompt =
			lang === "ar"
				? `لخّص واشرح هذا المحتوى باختصار:\n\n${clipboardPulse.text}`
				: `Summarize and explain this concisely:\n\n${clipboardPulse.text}`;
		setPendingAiText(prompt);
		setIsOpen(true);
		setNotchPanelMode("ai-chat");
		setClipboardPulse(null);
	}, [clipboardPulse, lang]);

	const handlePulseSaveShelf = useCallback(() => {
		if (!clipboardPulse) return;
		if (clipboardPulse.text) {
			addShelfText(clipboardPulse.text);
		} else if (clipboardPulse.image_path) {
			addShelfItems([clipboardPulse.image_path]);
		}
		setClipboardPulse(null);
	}, [clipboardPulse]);

	const showClipboardPulse =
		Boolean(clipboardPulse) &&
		!isOpen &&
		!showAthanBanner &&
		!showNotificationBanner &&
		(notchPanelMode === "status" || notchPanelMode === "music");
	const showMeetingBar =
		Boolean(meetingState?.active) &&
		!showClipboardPulse &&
		!isOpen &&
		!showAthanBanner &&
		!showNotificationBanner &&
		(notchPanelMode === "status" || notchPanelMode === "music");

	// The 24-hour clock is ~16px narrower than the 12-hour one.
	const clock24hTrim = timeFormat24h ? 16 : 0;

	// Calculate width dynamically based on enabled features
	const getDynamicWidth = () => {
		if (showAthanBanner) return isOpen ? 420 : 260;
		if (notchPanelMode === "translator" && notchTranslation) {
			if (notchTranslation.status === "loading") return 260;
			return notchTranslation.text.length > 260 ? 480 : 420;
		}
		if (notchPanelMode === "converter" && notchConverterToast) return 360;
		if (showNotificationBanner && winNotifications.activeBanner) return 420;
		if (showClipboardPulse && clipboardPulse) {
			return clipboardPulse.kind === "foreign-text" ? 210 : 280;
		}
		if (showMeetingBar) return 240;
		if (notchPanelMode === "voice" && voiceState) {
			if (voiceState.status === "recording") return 156;
			if (voiceState.status === "error") return 280;
			if (
				voiceState.status === "done" &&
				voiceState.final_text.trim().length > 0 &&
				(voiceState.target === "shelf" ||
					voiceState.target === "note" ||
					voiceState.target === "task")
			) {
				return 280;
			}
			return 88;
		}
		if (isCalendarMode) return 480;
		if (notchPanelMode === "prayer" && isOpen) return 480;
		if (notchPanelMode === "tasks" && isOpen) return 480;
		if (notchPanelMode === "ai-chat" && isOpen) return 480;
		if (notchPanelMode === "automations" && isOpen) return 480;
		if (notchPanelMode === "clipboard" && isOpen) return 480;
		if (notchPanelMode === "shelf") return lanDropSession || onlineShareResult ? 480 : 380;
		if (notchPanelMode === "command-center" && isOpen) return 350;
		if (notchPanelMode === "notifications") return 370;
		if (notchPanelMode === "wifi" || notchPanelMode === "bluetooth") return 350;
		if (showMusicOnStatusHover) {
			return 170 + (settingsVisualizerEnabled ? 30 : 0);
		}
		if (notchPanelMode === "status" && isHovered) {
			const totalWidgets = statusWidgets.left.length + statusWidgets.right.length;
			return Math.max(Math.min(200 + totalWidgets * 50, 380) - clock24hTrim, statusFitWidth);
		}
		if (isMusicMode && isOpen) return mediaLayout === "compact" ? 300 : 340;
		if ((showPowerPulse || showLowBatteryPulse || showUpdatePulse) && !isHovered && notchMode !== "peek") return 200;

		let w = 140 - clock24hTrim;
		if (isMusicMode) {
			if (settingsVisualizerEnabled && isPlaying) w += 30;
			if (settingsAlbumArtEnabled) w += 30;
		}

		return w;
	};

	const getDynamicHeight = () => {
		if (showAthanBanner) return isOpen ? 116 : 36;
		if (!isExpanded || !isVisible || isHidden) {
			return isImpacted ? 28.9 : 44.2;
		}
		if (notchPanelMode === "translator" && notchTranslation) {
			if (notchTranslation.status === "loading") return 88;
			const lineChars = notchTranslation.text.length > 260 ? 50 : 42;
			const explicitLines = notchTranslation.text.split("\n").length;
			const wrappedLines = Math.ceil(notchTranslation.text.length / lineChars);
			const estLines = Math.max(2, Math.min(8, Math.max(explicitLines, wrappedLines)));
			const bodyH = estLines * ((notchTranslation.fontSize || 15) + 8);
			return Math.min(268, Math.max(146, 36 + 56 + bodyH));
		}
		if (notchPanelMode === "converter" && notchConverterToast) {
			return notchConverterToast.status === "failed" && notchConverterToast.error ? 114 : 102;
		}
		if (showNotificationBanner && winNotifications.activeBanner) {
			const bodyText = winNotifications.activeBanner.body.trim();
			const bodyLines = bodyText
				? Math.min(3, Math.max(bodyText.split("\n").length, Math.ceil(bodyText.length / 46)))
				: 0;
			const actionsH = winNotifications.activeBanner.actions.length > 0 ? 34 : 0;
			const bodyH = bodyLines * 17;
			return Math.min(196, Math.max(106, 36 + 52 + bodyH + actionsH));
		}
		if (notchPanelMode === "voice" && voiceState) {
			return 38;
		}
		// Sized to the calendar's week-row count plus the timer's fixed content.
		if (notchPanelMode === "calendar") return calendarMonthRows >= 6 ? 305 : 273;
		if (notchPanelMode === "prayer") return isOpen ? 273 : 36;
		if (notchPanelMode === "tasks") return isOpen ? 284 : 36;
		if (notchPanelMode === "ai-chat") return isOpen ? 310 : 36;
		if (notchPanelMode === "automations") return isOpen ? 310 : 36;
		if (notchPanelMode === "clipboard") return isOpen ? 300 : 36;
		// Shelf expands on mode alone (no hover needed: there is no cursor
		// hover during an OS drag) and is sized to exactly one row of tiles,
		// plus room for the scrollbar once the tiles overflow it.
		if (notchPanelMode === "shelf") {
			if (lanDropSession || onlineShareResult) return 236;
			if (shelfItems.length === 0) return 148;
			return shelfOverflowing ? 214 : 200;
		}
		if (notchPanelMode === "command-center") return isOpen ? 230 : 36;
		if (notchPanelMode === "wifi" || notchPanelMode === "bluetooth") return 300;
		if (notchPanelMode === "notifications") return 310;
		if (notchPanelMode === "status") return 36;
		if (isMusicMode && isOpen) {
			const hasProgressBar = (mediaInfo.duration_ms ?? 0) > 0;
			let h = mediaLayout === "compact" ? (hasProgressBar ? 132 : 116) : 120;
			if (mediaLayout === "compact") {
				if (compactVolumeExpanded) h += 36;
			}
			return h;
		}
		return 36;
	};

	const isCalendarMode = notchPanelMode === "calendar";
	// Arrows switch between the two tool panels; wheel/swipe can also open one
	// directly from the collapsed pill or a live activity.
	const showPanelArrows =
		isOpen && asNotchPanel(notchPanelMode) !== null && NOTCH_PANELS.filter(panelAvailable).length > 1;

	// Close compact media player expansions when notch is unhovered or mode changes
	useEffect(() => {
		if (mediaLayout === "compact") {
			setCompactVolumeExpanded(false);
		}
	}, [isHovered, mediaLayout, notchPanelMode]);

	// The pill's target geometry: the animation springs toward it, and the
	// window region below is cut from it, so the region is already at the
	// final size while the pill animates.
	const showFixedWings =
		notchEnabled &&
		notchMode === "fixed" &&
		notchFixedWings &&
		isVisible &&
		!isHidden &&
		isReady;
	showFixedWingsRef.current = showFixedWings;

	const isRightCommandCenter =
		showFixedWings &&
		isOpen &&
		(notchPanelMode === "command-center" ||
			notchPanelMode === "wifi" ||
			notchPanelMode === "bluetooth" ||
			notchPanelMode === "notifications");
	const holdRightAnchor = isRightCommandCenter || rightCcClosing;

	const effectiveNotchAnchorPos: "left" | "center" | "right" = holdRightAnchor
		? "right"
		: showFixedWings
			? "center"
			: notchPosition;

	const pillTargetY = !isReady
		? 250
		: !notchEnabled
			? -150
			: isVisible
				? isHidden
					? -100
					: holdRightAnchor
						? 35
						: showFixedWings
							? 0
							: notchFloating && isImpacted
								? NOTCH_FLOAT_GAP
								: 0
				: -150;
	const showNotchNav =
		notchEnabled &&
		isOpen &&
		!isRightCommandCenter &&
		notchNavPosition !== "off" &&
		!showAthanBanner &&
		!showClipboardPulse &&
		!showMeetingBar &&
		notchPanelMode !== "voice" &&
		notchPanelMode !== "translator" &&
		notchPanelMode !== "converter" &&
		!(isMusicMode && !isCalendarMode);

	const isIntegratedNav = showNotchNav && notchNavPosition === "integrated";

	const pillTargetWidth = !isReady
		? 34
		: (isExpanded && isVisible && !isHidden) || showAthanBanner
			? getDynamicWidth() + (isIntegratedNav ? 36 : 0)
			: isImpacted
				? 39.1
				: 30.6;
	const navItems = useMemo<NotchNavItem[]>(() => {
		const list: NotchNavItem[] = [];
		if (!showFixedWings) list.push({ id: "command-center", label: nu.navHome });
		if (settingsCalendarEnabled) list.push({ id: "calendar", label: nu.navCalendar });
		if (settingsPrayerEnabled) list.push({ id: "prayer", label: nu.navPrayer });
		if (tasksConfig.enabled) list.push({ id: "tasks", label: nu.navTasks });
		if (aiChatConfig.enabled) list.push({ id: "ai-chat", label: nu.navAi });
		if (settingsAutomationsEnabled) {
			list.push({ id: "automations", label: t.automationsPanel.title });
		}
		if (settingsClipboardEnabled) list.push({ id: "clipboard", label: nu.navClipboard });
		list.push({ id: "shelf", label: nu.navShare });
		return list;
	}, [
		showFixedWings,
		settingsCalendarEnabled,
		settingsPrayerEnabled,
		tasksConfig.enabled,
		aiChatConfig.enabled,
		settingsClipboardEnabled,
		nu.navHome,
		nu.navCalendar,
		nu.navPrayer,
		nu.navTasks,
		nu.navAi,
		nu.navClipboard,
		nu.navShare
	]);

	const handleNavSelect = useCallback((panel: NotchNavTabId) => {
		setNotchPanelMode(panel);
		const remembered = asNotchPanel(panel);
		if (remembered !== null) {
			rememberPanel(remembered);
		}
		setIsOpen(true);
	}, []);

	const pillTargetHeight = !isReady
		? 34
		: rightCcClosing && !isOpen
			? 0
			: Math.max(36, getDynamicHeight() + (isIntegratedNav ? 30 : 0) - (isRightCommandCenter ? 36 : 0));
	const pillBottomRadius =
		isCalendarMode ||
		notchPanelMode === "prayer" ||
		notchPanelMode === "tasks" ||
		notchPanelMode === "ai-chat" ||
		notchPanelMode === "automations" ||
		notchPanelMode === "clipboard" ||
		notchPanelMode === "shelf" ||
		notchPanelMode === "translator" ||
		(showAthanBanner && isOpen)
			? 26
			: notchPanelMode === "converter" || notchPanelMode === "voice" || showNotificationBanner
				? 22
				: 18;
	targetBoxRef.current = {
		width: pillTargetWidth,
		height: pillTargetHeight,
		y: pillTargetY,
		visible: notchEnabled && isVisible && !isHidden
	};
	// Shadow and the edge flares beside the pill.
	pillTargetRef.current = notchPillBox(
		window.innerWidth,
		scale,
		pillTargetY,
		pillTargetWidth,
		pillTargetHeight,
		24,
		effectiveNotchAnchorPos,
		NOTCH_EDGE_INSET
	);

	// Clip the notch window to what it draws (see window_region.rs): outside
	// these rectangles the window takes no clicks, whatever its click-through
	// state. Syncs whenever target geometry or floating chrome changes.
	useEffect(() => {
		if (windowLabel) reportNotchRect.current();
	}, [
		windowLabel,
		notchEnabled,
		showFixedWings,
		notchWingActiveApp,
		notchWingWindowControls,
		notchWingStatus,
		isReady,
		isVisible,
		isHidden,
		isExpanded,
		isImpacted,
		isHovered,
		isOpen,
		notchPanelMode,
		notchPosition,
		pillTargetY,
		pillTargetWidth,
		pillTargetHeight,
		scale,
		notchFloating,
		settingsCornersEnabled,
		statusTooltip?.id,
		mediaInfo.has_media,
		shelfItems.length,
		showAthanBanner,
		showNotificationBanner,
		winNotifications.activeBanner?.id,
		winNotifications.activeBanner?.actions.length,
		notchTranslation?.id,
		notchTranslation?.status,
		notchTranslation?.text,
		notchConverterToast?.id,
		notchConverterToast?.status
	]);

	const renderShelfBubble = (clustered: boolean) =>
		notchEnabled && showShelfBubble ? (
			<motion.button
				key="shelf-bubble"
				ref={shelfBubbleRef}
				type="button"
				className={`activity-bubble shelf-bubble ${isHovered ? "expanded" : ""} ${notchFloating ? "is-floating" : ""} ${lanDropSession ? "is-landrop-live" : ""}`}
				aria-label={nu.shelfBubbleAria(shelfItems.length)}
				style={clustered ? undefined : { right: "100%", marginRight: 8 }}
				initial={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: 28 }
				}
				animate={{ opacity: 1, scale: 1, x: 0 }}
				exit={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: 28 }
				}
				transition={{
					type: "spring",
					stiffness: 400,
					damping: 31,
					opacity: { duration: 0.15 }
				}}
				onAnimationComplete={() => reportNotchRect.current()}
				onMouseEnter={() => {
					cancelClockHover();
					setIsHovered(false);
				}}
				onClick={(e) => {
					e.stopPropagation();
					setIsHovered(true);
					openNotch("shelf");
				}}
			>
				{(lanDropSession || onlineShareResult?.is_live_tunnel) && (
					<span className="shelf-bubble-live-dot" aria-hidden="true" />
				)}
				{shelfItems.length > 0 ? (
					<>
						<Inbox size={notchFloating ? 13 : 12} strokeWidth={2.4} />
						<span>{shelfItems.length}</span>
					</>
				) : (
					<QrCode size={notchFloating ? 13 : 12} strokeWidth={2.2} />
				)}
			</motion.button>
		) : null;

	const renderMusicBubble = (clustered: boolean) =>
		notchEnabled && showMusicBubble ? (
			<motion.button
				key="music-bubble"
				ref={musicBubbleRef}
				type="button"
				className={`activity-bubble ${isHovered ? "expanded" : ""} ${notchFloating ? "is-floating" : ""}`}
				aria-label={nu.musicBubbleAria(mediaInfo.title)}
				style={clustered ? undefined : { left: "100%", marginLeft: 8 }}
				initial={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: -28 }
				}
				animate={{ opacity: 1, scale: 1, x: 0 }}
				exit={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: -28 }
				}
				transition={{
					type: "spring",
					stiffness: 400,
					damping: 31,
					opacity: { duration: 0.15 }
				}}
				onAnimationComplete={() => reportNotchRect.current()}
				onMouseEnter={() => {
					cancelClockHover();
					setIsHovered(false);
				}}
				onClick={(e) => {
					e.stopPropagation();
					setIsHovered(true);
					openNotch("music");
				}}
			>
				{settingsAlbumArtEnabled && albumArtUrl ? (
					<img src={albumArtUrl} alt="" draggable={false} />
				) : (
					<Music size={14} strokeWidth={2.2} />
				)}
			</motion.button>
		) : null;

	return (
		<div className="screen" style={{ overflow: "hidden" }}>
			{/* Screen Corners (Top) */}
			<AnimatePresence>
				{isVisible && settingsCornersEnabled && (
					<>
						<motion.div
							className="screen-corner top-left"
							initial={{ opacity: 0 }}
							animate={{ opacity: 1, filter: "blur(0px)" }}
							exit={{ opacity: 0, filter: "blur(10px)" }}
						/>
						<motion.div
							className="screen-corner top-right"
							initial={{ opacity: 0 }}
							animate={{ opacity: 1, filter: "blur(0px)" }}
							exit={{ opacity: 0, filter: "blur(10px)" }}
						/>
					</>
				)}
			</AnimatePresence>

			<div
				style={{
					zoom: scale,
					width: "100%",
					display: "flex",
					position: "relative"
				}}
			>
				{showFixedWings && (
					<NotchFixedWings
						notchPosition={notchPosition}
						showActiveApp={notchWingActiveApp}
						showWindowControls={notchWingWindowControls}
						showStatus={notchWingStatus}
						statusContent={
							notchWingStatus
								? [...statusWidgets.left, ...statusWidgets.right]
										.map(renderStatusWidget)
										.filter(Boolean)
								: null
						}
						showCenterClock={!isOpen || holdRightAnchor}
						centerClockText={time}
						onOpenCenter={() => {
							if (isOpen && !isRightCommandCenter) {
								setIsOpen(false);
							} else {
								if (rightCcCloseTimerRef.current) {
									window.clearTimeout(rightCcCloseTimerRef.current);
									rightCcCloseTimerRef.current = null;
								}
								setRightCcClosing(false);
								openNotch(openingPanel());
							}
						}}
						onToggleRightControls={() => {
							if (isRightCommandCenter) {
								startRightCcClose();
								setIsOpen(false);
								setNotchPanelMode(restingModeRef.current);
							} else {
								if (rightCcCloseTimerRef.current) {
									window.clearTimeout(rightCcCloseTimerRef.current);
									rightCcCloseTimerRef.current = null;
								}
								setRightCcClosing(false);
								setNotchPanelMode("command-center");
								setIsOpen(true);
							}
						}}
						isRightControlsOpen={isRightCommandCenter}
						wifiEnabled={true}
						bluetoothEnabled={bluetoothEnabled}
						controlsAriaLabel={nu.navHome}
						labels={{
							pinTitle: t.notch.wingPinTitle,
							unpinTitle: t.notch.wingUnpinTitle,
							snapLeft: t.notch.wingSnapLeft,
							snapRight: t.notch.wingSnapRight
						}}
						onMouseEnter={() => setIsNotchHovered(true)}
						onMouseLeave={() => setIsNotchHovered(false)}
					/>
				)}
				<div
					className="notch-anchor"
					style={{
						marginLeft: effectiveNotchAnchorPos === "left" ? NOTCH_EDGE_INSET : "auto",
						marginRight: effectiveNotchAnchorPos === "right" ? 12 : "auto"
					}}
				>
				<motion.div
					ref={notchRef}
					className={`zenith-notch ${isHovered ? "expanded" : ""} ${isImpacted ? "is-impacted" : ""} ${isDragHovering ? "drag-hover" : ""} ${showFixedWings ? "is-topbar-merged" : ""} ${holdRightAnchor ? "is-right-cc" : ""} ${isOpen ? "is-open" : ""} ${showNotchNav && notchNavPosition === "integrated" ? "has-integrated-nav" : ""} ${notchPanelMode === "translator" && notchTranslation ? "is-translator" : ""} ${notchPanelMode === "converter" && notchConverterToast ? `is-converter is-converter-${notchConverterToast.status}` : ""} ${showNotificationBanner ? "is-notification-banner" : ""}`}
					onMouseEnter={() => {
						if (!notchEnabled || (notchMode === "work" && isHidden)) return;
						setIsNotchHovered(true);
					}}
					onMouseLeave={() => setIsNotchHovered(false)}
					onWheel={handleWheel}
					initial={{
						y: 250,
						width: 30.6,
						height: 44.2,
						borderTopLeftRadius: 18,
						borderTopRightRadius: 18,
						borderBottomLeftRadius: 18,
						borderBottomRightRadius: 18,
						scaleX: 1,
						scaleY: 1,
						opacity: 0
					}}
					animate={{
						y: pillTargetY,
						width: pillTargetWidth,
						height: pillTargetHeight,
						opacity: notchEnabled && isVisible && !rightCcClosing && (!showFixedWings || isOpen) ? 1 : 0,
						scaleX: 1,
						scaleY: 1,
						borderTopLeftRadius: (isImpacted && !notchFloating) || showFixedWings ? 0 : pillBottomRadius,
						borderTopRightRadius: (isImpacted && !notchFloating) || showFixedWings ? 0 : pillBottomRadius,
						borderBottomLeftRadius: pillBottomRadius,
						borderBottomRightRadius: pillBottomRadius,
						filter: notchEnabled && isVisible && !rightCcClosing && (!showFixedWings || isOpen) ? "blur(0px)" : "blur(8px)",
						pointerEvents: notchEnabled && isVisible && !rightCcClosing && (!showFixedWings || isOpen) ? "auto" : "none"
					}}
					onClick={(e) => {
						e.stopPropagation();
						if (!notchEnabled) return;
						if (showAthanBanner) {
							if (!isOpen) setIsOpen(true);
							return;
						}
						if (!isOpen) openNotch(openingPanel());
					}}
					onHoverStart={() => {
						releaseDeferredRef.current = false;
						if (isOpenRef.current || notchPanelModeRef.current !== "status") {
							setIsHovered(true);
						}
						// Hovering the shelf cancels its post-drop auto-close.
						if (notchPanelMode === "shelf") clearShelfCollapse();
					}}
					onHoverEnd={() => {
						cancelClockHover();
						if (!isOpenRef.current && notchPanelModeRef.current === "status") {
							setIsHovered(false);
						}
						if (!isEdgeHoveredRef.current) releaseNotchHover();
					}}
					style={{ originY: 0 }}
					transition={{
						width: { type: "spring", stiffness: 400, damping: 31 },
						height: { type: "spring", stiffness: 450, damping: 29 },
						y: { type: "spring", stiffness: 550, damping: 45, mass: 0.8, restDelta: 0.001 },
						opacity: { duration: 0.2 },
						borderTopLeftRadius: { type: "spring", stiffness: 1000, damping: 40 },
						borderTopRightRadius: { type: "spring", stiffness: 1000, damping: 40 },
						borderBottomLeftRadius: { type: "spring", stiffness: 1000, damping: 40 },
						borderBottomRightRadius: { type: "spring", stiffness: 1000, damping: 40 },
						default: { type: "spring", stiffness: 500, damping: 30, mass: 1 }
					}}
				>
					<EdgeSurface edge="top" flares={isImpacted && !notchFloating && !showFixedWings} />
					<AnimatePresence>
						{isMusicMode && settingsAmbienceEnabled && albumArtUrl && isOpen && !isCalendarMode && (
							<motion.div
								className="notch-ambient-glow"
								initial={{ opacity: 0 }}
								animate={{ opacity: 1 }}
								exit={{ opacity: 0 }}
								transition={{ duration: 0.15 }}
							>
								<AnimatePresence mode="wait">
									<motion.img
										key={albumArtUrl}
										src={albumArtUrl}
										alt=""
										draggable={false}
										initial={{ opacity: 0, scale: 1.1 }}
										animate={{ opacity: 1, scale: 1.8 }}
										exit={{ opacity: 0 }}
										transition={{ duration: 0.3 }}
									/>
								</AnimatePresence>
							</motion.div>
						)}
					</AnimatePresence>
					<AnimatePresence mode="wait">
						{isExpanded && (
							<motion.div
								key="zenith-content"
								initial={{ opacity: 0 }}
								animate={{ opacity: 1 }}
								exit={{ opacity: 0 }}
								transition={{ duration: 0.1 }}
								style={{
									width: "100%",
									height: "100%",
									display: "flex",
									flexDirection: "column",
									alignItems: "center",
									position: "relative",
									borderRadius: "inherit"
								}}
							>
								{/* Athan Dynamic Island Alert Banner */}
								<AnimatePresence>
									{showAthanBanner && (
										<motion.div
											key="athan-notch-banner"
											className={`athan-banner-wrapper ${isOpen ? "is-expanded" : "is-collapsed"}`}
											initial={{ opacity: 0, scale: 0.96 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, scale: 0.96, transition: { duration: 0.15 } }}
											transition={{ type: "spring", stiffness: 450, damping: 32 }}
										>
											<AthanNotchBanner
												isExpanded={isOpen}
												onExpand={() => setIsOpen(true)}
												prayerKey={prayerTimes.athanPrayerKey || prayerTimes.activePrayer || "Asr"}
												prayerNameAr={prayerTimes.athanPrayerName || "الصلاة"}
												variant={prayerTimes.athanVariant}
												formattedTime={
													prayerTimes.timings
														? formatPrayerTime(
																prayerTimes.timings[
																	prayerTimes.athanPrayerKey || prayerTimes.activePrayer || "Asr"
																],
																timeFormat24h,
																prayerTimes.timeOffset
														  )
														: "--:--"
												}
												isPlaying={prayerTimes.isPlayingAthan}
												onStopAthan={prayerTimes.stopAthan}
												onClose={() => {
													prayerTimes.stopAthan();
													prayerTimes.setAthanBannerVisible(false);
													setIsOpen(false);
												}}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								<AnimatePresence>
									{showClipboardPulse && clipboardPulse && (
										<motion.div
											key="context-pulse-bar"
											className="context-notch-wrapper"
											dir={dir}
											initial={{ opacity: 0, scale: 0.96 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, scale: 0.96, transition: { duration: 0.14 } }}
											transition={{ type: "spring", stiffness: 460, damping: 32 }}
										>
											<ContextClipboardPulseBar
												pulse={clipboardPulse}
												ocrBusy={ocrBusy}
												onTranslate={handlePulseTranslate}
												onOcr={handlePulseOcr}
												onConvert={handlePulseConvert}
												onSummarize={handlePulseSummarize}
												onSaveShelf={handlePulseSaveShelf}
												onDismiss={() => setClipboardPulse(null)}
												labels={{
													translate: nu.contextTranslate,
													ocr: nu.contextOcr,
													convert: nu.contextConvert,
													summarizeAi: nu.contextSummarizeAi,
													saveShelf: nu.contextSaveShelf
												}}
											/>
										</motion.div>
									)}
									{showMeetingBar && meetingState && (
										<motion.div
											key="context-meeting-bar"
											className="context-notch-wrapper"
											dir={dir}
											initial={{ opacity: 0, scale: 0.96 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, scale: 0.96, transition: { duration: 0.14 } }}
											transition={{ type: "spring", stiffness: 460, damping: 32 }}
										>
											<ContextMeetingBar
												meeting={meetingState}
												recording={meetingRecording}
												onToggleMute={handleToggleMeetingMute}
												onToggleRecord={handleToggleMeetingRecord}
												labels={{
													mute: nu.contextMeetingMute,
													unmute: nu.contextMeetingUnmute,
													camOn: nu.contextMeetingCamOn,
													camOff: nu.contextMeetingCamOff,
													record: nu.contextMeetingRecord,
													stopRecord: nu.contextMeetingStopRecord
												}}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Faster Waiting Transition Area */}
								<AnimatePresence mode="wait">
									{!showAthanBanner &&
										!showClipboardPulse &&
										!showMeetingBar &&
										notchPanelMode !== "voice" && (
										isOpen && isMusicMode && !isCalendarMode ? (
											<motion.div
											key="expanded-music"
											className="expanded-music-container"
											initial={{ opacity: 0, scale: 0.98 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, scale: 0.98, transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 500, damping: 30 }}
										>
											{mediaLayout === "compact" ? (
												<CompactMediaPlayer
													mediaInfo={mediaInfo}
													albumArtUrl={albumArtUrl}
													albumArtKey={albumArtKey}
													isPlaying={isPlaying}
													volume={displayVolume}
													volumeExpanded={compactVolumeExpanded}
													onVolumeExpandedChange={setCompactVolumeExpanded}
													onTogglePlayPause={togglePlayPause}
													onVolumeChange={handleVolumeChange}
													prevFront={prevFront}
													prevBack={prevBack}
													nextFront={nextFront}
													nextBack={nextBack}
													onAnimatePrev={animatePrev}
													onAnimateNext={animateNext}
													onLayoutChange={(layout) => {
														setMediaLayout(layout);
														localStorage.setItem("zenith-media-layout", layout);
														invoke("save_setting", {
															key: "zenith-media-layout",
															value: layout
														}).catch(console.error);
														window.dispatchEvent(
															new CustomEvent("settings-changed", {
																detail: { key: "media-layout", value: layout }
															})
														);
													}}
												/>
											) : (
												<div className="compact-premium-layout">
													<div className="album-art-section">
														<motion.div
															className="premium-album-art"
															whileHover={{ scale: 1.05 }}
															whileTap={{ scale: 0.95 }}
															onClick={(e) => {
																e.stopPropagation();
																setMediaLayout("compact");
																localStorage.setItem("zenith-media-layout", "compact");
																invoke("save_setting", {
																	key: "zenith-media-layout",
																	value: "compact"
																}).catch(console.error);
																window.dispatchEvent(
																	new CustomEvent("settings-changed", {
																		detail: { key: "media-layout", value: "compact" }
																	})
																);
															}}
															style={{ cursor: "pointer" }}
														>
															<AnimatePresence mode="wait" initial={false}>
																{albumArtUrl ? (
																	<motion.img
																		key={`art-${albumArtKey}`}
																		src={albumArtUrl}
																		alt="Art"
																		initial={{ rotateY: 90, opacity: 0 }}
																		animate={{ rotateY: 0, opacity: 1 }}
																		exit={{ rotateY: -90, opacity: 0 }}
																		transition={{ duration: 0.3, ease: "easeInOut" }}
																		style={{ width: "100%", height: "100%", objectFit: "cover" }}
																	/>
																) : (
																	<motion.div
																		key="placeholder"
																		className="art-placeholder-mini"
																		initial={{ rotateY: 90, opacity: 0 }}
																		animate={{ rotateY: 0, opacity: 1 }}
																		exit={{ rotateY: -90, opacity: 0 }}
																		transition={{ duration: 0.3, ease: "easeInOut" }}
																	>
																		<MusicNoteIcon size={32} className="music-placeholder-svg" />
																	</motion.div>
																)}
															</AnimatePresence>
														</motion.div>
													</div>

													<div className="metadata-controls-section-middle">
														<div className="track-header-row">
															<div className="track-info-middle">
																<TitleMarquee title={mediaInfo.title} />
																<span className="premium-artist">{mediaInfo.artist}</span>
															</div>
															<div className="header-visualizer-wrap">
																<div className="header-visualizer">
																	<Visualizer isPlaying={isPlaying} bars={5} height={18} />
																</div>
																<motion.button
																	className="classic-audio-output-btn"
																	onClick={(e) => {
																		e.stopPropagation();
																		invoke("open_sound_settings").catch(() => {});
																	}}
																	whileTap={{ scale: 0.9 }}
																	title={nu.audioOutput}
																>
																	<HeadphonesIcon size={20} style={{ opacity: 0.5 }} />
																</motion.button>
															</div>
														</div>

														<div className="controls-row-sleek">
															<motion.button
																className="sleek-btn previous-btn"
																onClick={(e) => {
																	e.stopPropagation();
																	animatePrev();
																}}
																whileHover={{ scale: 1.2 }}
																whileTap={{ scale: 0.9 }}
																transition={{ type: "spring", stiffness: 400, damping: 25 }}
															>
																<div
																	style={{
																		position: "relative",
																		width: 32,
																		height: 16,
																		overflow: "hidden"
																	}}
																>
																	<motion.div
																		animate={prevBack}
																		style={{
																			position: "absolute",
																			inset: 0,
																			display: "flex",
																			alignItems: "center",
																			justifyContent: "center"
																		}}
																	>
																		<SkipBackIcon size={32} />
																	</motion.div>
																	<motion.div
																		animate={prevFront}
																		style={{
																			position: "absolute",
																			inset: 0,
																			display: "flex",
																			alignItems: "center",
																			justifyContent: "center"
																		}}
																	>
																		<SkipBackIcon size={32} />
																	</motion.div>
																</div>
															</motion.button>

															<motion.button
																className="sleek-btn play-pause-btn-floating"
																onClick={(e) => {
																	e.stopPropagation();
																	togglePlayPause();
																}}
																whileHover={{ scale: 1.2 }}
																whileTap={{ scale: 0.95 }}
																transition={{ type: "spring", stiffness: 400, damping: 25 }}
															>
																<AnimatePresence mode="wait" initial={false}>
																	<motion.div
																		key={isPlaying ? "pause" : "play"}
																		initial={{ opacity: 0, scale: 0.8 }}
																		animate={{ opacity: 1, scale: 1 }}
																		exit={{ opacity: 0, scale: 0.8 }}
																		transition={{ duration: 0.15 }}
																		style={{
																			display: "flex",
																			alignItems: "center",
																			justifyContent: "center"
																		}}
																	>
																		{isPlaying ? <PauseIcon size={26} /> : <PlayIcon size={26} />}
																	</motion.div>
																</AnimatePresence>
															</motion.button>

															<motion.button
																className="sleek-btn next-btn"
																onClick={(e) => {
																	e.stopPropagation();
																	animateNext();
																}}
																whileHover={{ scale: 1.2 }}
																whileTap={{ scale: 0.9 }}
																transition={{ type: "spring", stiffness: 400, damping: 25 }}
															>
																<div
																	style={{
																		position: "relative",
																		width: 32,
																		height: 16,
																		overflow: "hidden"
																	}}
																>
																	<motion.div
																		animate={nextBack}
																		style={{
																			position: "absolute",
																			inset: 0,
																			display: "flex",
																			alignItems: "center",
																			justifyContent: "center"
																		}}
																	>
																		<SkipForwardIcon size={32} />
																	</motion.div>
																	<motion.div
																		animate={nextFront}
																		style={{
																			position: "absolute",
																			inset: 0,
																			display: "flex",
																			alignItems: "center",
																			justifyContent: "center"
																		}}
																	>
																		<SkipForwardIcon size={32} />
																	</motion.div>
																</div>
															</motion.button>
														</div>

														<div className="volume-slider-container">
															<VolumeLowIcon size={12} style={{ opacity: 0.5 }} />
															<div className="slider-track-premium">
																<input
																	type="range"
																	min="0"
																	max="1"
																	step="0.01"
																	value={displayVolume}
																	onChange={(e) => handleVolumeChange(parseFloat(e.target.value))}
																	onPointerDown={(e) => e.stopPropagation()}
																	onClick={(e) => e.stopPropagation()}
																	className="premium-slider"
																/>
																<div
																	className="slider-progress-fill"
																	style={{ width: `${displayVolume * 100}%` }}
																/>
															</div>
															<VolumeHighIcon size={14} style={{ opacity: 0.5 }} />
														</div>
													</div>
												</div>
											)}
										</motion.div>
									) : (
										<motion.div
											key="standard-view-group"
											initial={{ opacity: 0, y: -5 }}
											animate={{ opacity: 1, y: 0 }}
											exit={{ opacity: 0, y: 5, transition: { duration: 0.1 } }}
											transition={{ duration: 0.2 }}
											style={{ width: "100%" }}
										>
											<div className="main-row">
												<AnimatePresence mode="wait">
													{(showPowerPulse || showLowBatteryPulse || showUpdatePulse) &&
													!isHovered &&
													notchMode !== "peek" ? (
														showUpdatePulse ? (
															<motion.div
																key="update-pulse-view"
																initial={{ opacity: 0, scale: 0.95, filter: "blur(4px)" }}
																animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
																exit={{ opacity: 0, scale: 1.05, filter: "blur(4px)" }}
																className="power-pulse-content"
															>
																<GreenDownArrowIcon />
																<span className="label" style={{ color: "#32D74B" }}>
																	{nu.updateAvailable}
																</span>
															</motion.div>
														) : (
															<motion.div
																key="pulse-view"
																initial={{ opacity: 0, scale: 0.95, filter: "blur(4px)" }}
																animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
																exit={{ opacity: 0, scale: 1.05, filter: "blur(4px)" }}
																className="power-pulse-content"
															>
																{updateAvailable && <GreenDownArrowIcon />}
																<BatteryIcon
																	charging={isCharging}
																	level={batteryLevel}
																	threshold={lowBatteryThreshold}
																/>
																<span
																	className="label"
																	style={{ color: showLowBatteryPulse ? "#FF453A" : "inherit" }}
																>
																	{showLowBatteryPulse
																		? nu.lowBattery
																		: isCharging
																			? nu.charging
																			: nu.onBattery}{" "}
																	• {batteryLevel}%
																</span>
															</motion.div>
														)
													) : (
														<motion.div
															key="standard-view"
															className="main-row-inner"
															initial={{ opacity: 0 }}
															animate={{ opacity: 1 }}
															exit={{ opacity: 0 }}
														>
															{/* Left: music on hover while a paused session remains, otherwise status widgets */}
															<div className="side-content left">
																{showCompactMusicIcons && settingsVisualizerEnabled ? (
																	<AnimatePresence>
																		{settingsVisualizerEnabled && (
																			<motion.div
																				key="visualizer"
																				initial={{ scale: 0.8, opacity: 0 }}
																				animate={{ scale: 1, opacity: 1 }}
																				exit={{ scale: 0.8, opacity: 0 }}
																			>
																				<Visualizer isPlaying={isPlaying} />
																			</motion.div>
																		)}
																	</AnimatePresence>
																) : !showCompactMusicIcons && (isHovered || isOpen) && !(showFixedWings && notchWingStatus) && statusWidgets.left.length > 0 ? (
																	<motion.div
																		key="left-widgets"
																		ref={leftWidgetsRef}
																		className="passive-features-group"
																		initial={{ opacity: 0 }}
																		animate={{ opacity: 1 }}
																		exit={{ opacity: 0 }}
																		transition={{ duration: 0.2 }}
																	>
																		{statusWidgets.left.map(renderStatusWidget)}
																	</motion.div>
																) : null}
															</div>

															{/* Center - Time (always visible) */}
															<div className="time-center" ref={timeCenterRef}>
																<AnimatePresence>
																	{showPanelArrows && (
																		<motion.button
																			key="panel-prev"
																			type="button"
																			className="panel-arrow prev"
																			aria-label="Previous panel"
																			initial={{ opacity: 0, x: 4 }}
																			animate={{ opacity: 1, x: 0 }}
																			exit={{ opacity: 0, x: 4 }}
																			transition={{ duration: 0.15 }}
																			onClick={(e) => {
																				e.stopPropagation();
																				cyclePanel(-1);
																			}}
																		>
																			<ChevronLeft size={12} strokeWidth={2.5} />
																		</motion.button>
																	)}
																</AnimatePresence>
																<div
																	className="time-flip-container"
																	onClick={toggleCalendarMode}
																	onMouseEnter={() => {
																		releaseDeferredRef.current = false;
																		cancelClockHover();
																		if (isHovered) return;
																		clockHoverTimerRef.current = window.setTimeout(() => {
																			clockHoverTimerRef.current = null;
																			setIsHovered(true);
																		}, 220);
																	}}
																	onMouseLeave={cancelClockHover}
																>
																	<AnimatePresence initial={false}>
																		{timerSeconds > 0 || isTimerFinished ? (
																			<motion.span
																				key="timer"
																				className={`time compact-timer ${isTimerFinished ? "timer-finished" : ""}`}
																				initial={{ rotateX: -90, opacity: 0 }}
																				animate={{ rotateX: 0, opacity: 1 }}
																				exit={{ rotateX: 90, opacity: 0 }}
																				transition={{ type: "spring", stiffness: 600, damping: 30 }}
																			>
																				{isTimerFinished && (
																					<BellRing
																						size={13}
																						strokeWidth={2.5}
																						className="timer-bell"
																					/>
																				)}
																				{formatTimerTime(timerSeconds)}
																			</motion.span>
																		) : (
																			<motion.span
																				key="clock"
																				className="time"
																				initial={{ rotateX: -90, opacity: 0 }}
																				animate={{ rotateX: 0, opacity: 1 }}
																				exit={{ rotateX: 90, opacity: 0 }}
																				transition={{ type: "spring", stiffness: 600, damping: 30 }}
																			>
																				{time}
																			</motion.span>
																		)}
																	</AnimatePresence>
																</div>
																<AnimatePresence>
																	{showPanelArrows && (
																		<motion.button
																			key="panel-next"
																			type="button"
																			className="panel-arrow next"
																			aria-label="Next panel"
																			initial={{ opacity: 0, x: -4 }}
																			animate={{ opacity: 1, x: 0 }}
																			exit={{ opacity: 0, x: -4 }}
																			transition={{ duration: 0.15 }}
																			onClick={(e) => {
																				e.stopPropagation();
																				cyclePanel(1);
																			}}
																		>
																			<ChevronRight size={12} strokeWidth={2.5} />
																		</motion.button>
																	)}
																</AnimatePresence>
																{updateAvailable && showUpdateIndicator && (
																	<div className="update-dot" />
																)}
															</div>

															{/* Right: album art on a retained music session, otherwise status widgets */}
															<div className="side-content right">
																{showCompactMusicIcons && (settingsAlbumArtEnabled || showMusicOnStatusHover) ? (
																	<AnimatePresence mode="wait">
																		<motion.div
																			key="album-art"
																			className="album-art-glow-wrapper"
																			initial={{ opacity: 0, scale: 0.8 }}
																			animate={{ opacity: 1, scale: 1 }}
																			exit={{ opacity: 0, y: -20, scale: 0.8, filter: "blur(8px)" }}
																			transition={{ duration: 0.12 }}
																		>
																			{settingsAlbumArtEnabled && albumArtUrl && settingsCompactGlowEnabled && (
																				<img
																					src={albumArtUrl}
																					alt=""
																					className="album-art-glow-bg"
																					draggable={false}
																				/>
																			)}
																			<button
																				className={`album-art album-art-activity${!isPlaying ? " paused" : ""}`}
																				aria-label={nu.musicBubbleAria()}
																				onClick={(e) => {
																					e.stopPropagation();
																					openNotch("music");
																				}}
																				onContextMenu={(e) => {
																					e.preventDefault();
																					e.stopPropagation();
																					skipPrevious();
																				}}
																			>
																				<div className="album-art-inner">
																					<AnimatePresence mode="wait" initial={false}>
																						{settingsAlbumArtEnabled && albumArtUrl ? (
																							<motion.img
																								key={`compact-art-${albumArtKey}`}
																								src={albumArtUrl}
																								alt="Art"
																								draggable={false}
																								initial={{ rotateY: 90, opacity: 0 }}
																								animate={{ rotateY: 0, opacity: 1 }}
																								exit={{ rotateY: -90, opacity: 0 }}
																								transition={{ duration: 0.25, ease: "easeInOut" }}
																								style={{
																									width: "100%",
																									height: "100%",
																									objectFit: "cover"
																								}}
																							/>
																						) : (
																							<motion.div
																								key="compact-placeholder"
																								className="album-art-placeholder"
																								initial={{ rotateY: 90, opacity: 0 }}
																								animate={{ rotateY: 0, opacity: 1 }}
																								exit={{ rotateY: -90, opacity: 0 }}
																								transition={{ duration: 0.25, ease: "easeInOut" }}
																							>
																								<MusicNoteIcon className="music-placeholder-svg-small" />
																							</motion.div>
																						)}
																					</AnimatePresence>
																				</div>
																			</button>
																		</motion.div>
																	</AnimatePresence>
																) : !showCompactMusicIcons && (isHovered || isOpen) && !(showFixedWings && notchWingStatus) && statusWidgets.right.length > 0 ? (
																	<motion.div
																		key="right-widgets"
																		ref={rightWidgetsRef}
																		className="passive-features-group"
																		initial={{ opacity: 0 }}
																		animate={{ opacity: 1 }}
																		exit={{ opacity: 0 }}
																		transition={{ duration: 0.2 }}
																	>
																		{statusWidgets.right.map(renderStatusWidget)}
																	</motion.div>
																) : null}
															</div>
														</motion.div>
													)}
												</AnimatePresence>
											</div>
										</motion.div>
									))}
								</AnimatePresence>

								{/* Wi-Fi networks, opened from the controls panel's Wi-Fi tile */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "wifi" && (
										<motion.div
											key="wifi-view"
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<WifiPanel
												enabled={wifiEnabled}
												onToggle={toggleWifi}
												onBack={() => setNotchPanelMode("command-center")}
												onPinChange={setNotchPinned}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Bluetooth devices, opened from the controls panel's Bluetooth tile */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "bluetooth" && (
										<motion.div
											key="bluetooth-view"
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<BluetoothPanel
												enabled={bluetoothEnabled}
												busy={bluetoothBusy}
												onToggle={toggleBluetooth}
												onBack={() => setNotchPanelMode("command-center")}
												onPinChange={setNotchPinned}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Notifications Panel, opened from Command Center's Bell button */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "notifications" && (
										<motion.div
											key="notifications-view"
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<NotificationPanel
												onBack={() => setNotchPanelMode("command-center")}
												openSettingsWindow={openSettingsWindow}
												notificationsEnabled={notificationsEnabled}
												onToggleNotifications={toggleNotificationsSetting}
												notificationsSilent={notificationsSilent}
												onToggleSilent={toggleNotificationsSilentSetting}
												notificationsNotchEnabled={notificationsNotchEnabled}
												onToggleNotchDelivery={toggleNotificationsNotchSetting}
												notifications={winNotifications.notifications}
												onDismissNotification={winNotifications.dismissNotification}
												onClearAllNotifications={winNotifications.clearAllNotifications}
												onActivateNotification={winNotifications.activateNotification}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								<AnimatePresence>
									{showNotificationBanner && winNotifications.activeBanner && (
										<NotchNotificationBanner
											key={`notif-slot-${winNotifications.activeBanner.id}`}
											item={winNotifications.activeBanner}
											durationMs={winNotifications.bannerDurationMs}
											remainingMs={winNotifications.bannerRemainingMs}
											isPaused={isHovered || isNotchHovered}
											onDismiss={winNotifications.dismissBanner}
											onActivate={winNotifications.activateNotification}
										/>
									)}
								</AnimatePresence>

								{/* Command Center Panel */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "command-center" && (
										<motion.div
											className="command-center-content-minimal"
											dir={dir}
											onClick={(e) => e.stopPropagation()}
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											{/* Pills Grid */}
											<div className="cc-pills-grid">
												{/* Wi-Fi Pill */}
												<div
													className={`cc-pill-tile ${wifiEnabled ? "active" : ""}`}
													onClick={(e) => {
														e.stopPropagation();
														toggleWifi();
													}}
													onContextMenu={handleWifiRightClick}
													title={nu.wifiTitle}
												>
													<div className="cc-pill-icon-wrapper">
														<WifiIcon enabled={wifiEnabled} connected={wifiConnected} />
													</div>
													<div className="cc-pill-info">
														<span className="cc-pill-title">{nu.wifi}</span>
														<span className="cc-pill-status">
															{wifiStatus === null
																? "…"
																: !wifiEnabled
																	? t.common.off
																	: wifiConnected
																		? (wifiStatus?.ssid ?? t.common.connected)
																		: t.common.notConnected}
														</span>
													</div>
													<button
														className="cc-pill-more"
														aria-label={nu.wifiNetworks}
														title={nu.wifiNetworks}
														onClick={(e) => {
															e.stopPropagation();
															setNotchPanelMode("wifi");
														}}
													>
														<ChevronRight />
													</button>
												</div>

												{/* Dock Mode Pill */}
												<div
													className={`cc-pill-tile ${dockMode === "fixed" ? "active" : ""}`}
													onClick={toggleDockModeSetting}
													title={nu.dockModeTitle}
												>
													<div className="cc-pill-icon-wrapper">
														<DockIcon />
													</div>
													<div className="cc-pill-info">
														<span className="cc-pill-title">{nu.dockMode}</span>
														<span className="cc-pill-status">
															{dockMode === "fixed"
																? t.dock.modeFixed
																: dockMode === "smart"
																	? t.dock.modeSmart
																	: t.dock.modePeek}
														</span>
													</div>
												</div>

												{/* Bluetooth Pill */}
												<div
													className={`cc-pill-tile ${bluetoothEnabled ? "active" : ""} ${bluetoothBusy ? "busy" : ""}`}
													aria-busy={bluetoothBusy}
													onClick={(e) => {
														e.stopPropagation();
														if (!bluetoothBusy) void toggleBluetooth();
													}}
													onContextMenu={handleBluetoothRightClick}
													title={nu.bluetoothTitle}
												>
													<div className="cc-pill-icon-wrapper">
														<BluetoothIcon />
													</div>
													<div className="cc-pill-info">
														<span className="cc-pill-title">{nu.bluetooth}</span>
														<span className="cc-pill-status">
															{!bluetoothEnabled
																? t.common.off
																: btConnectedNames.length === 1
																	? btConnectedNames[0]
																	: btConnectedNames.length > 1
																		? nu.bluetoothConnectedCount(btConnectedNames.length)
																		: t.common.on}
														</span>
													</div>
													<button
														className="cc-pill-more"
														aria-label={nu.bluetoothDevices}
														title={nu.bluetoothDevices}
														onClick={(e) => {
															e.stopPropagation();
															setNotchPanelMode("bluetooth");
														}}
													>
														<ChevronRight />
													</button>
												</div>

												{/* Notch Mode Pill */}
												<div
													className={`cc-pill-tile ${notchMode === "fixed" ? "active" : ""}`}
													onClick={toggleNotchModeSetting}
													title={nu.notchModeTitle}
												>
													<div className="cc-pill-icon-wrapper">
														<NotchIcon />
													</div>
													<div className="cc-pill-info">
														<span className="cc-pill-title">{nu.notchMode}</span>
														<span className="cc-pill-status">
															{notchMode === "fixed"
																? t.notch.modeFixed
																: notchMode === "smart"
																	? t.notch.modeSmart
																	: notchMode === "work"
																		? t.notch.modeWork
																		: t.notch.modePeek}
														</span>
													</div>
												</div>
											</div>

											{/* Circular Actions Row */}
											<div className="cc-circular-actions-row">
												<button
													className={`cc-circular-btn ${notificationsSilent ? "active" : ""}`}
													onClick={(e) => {
														e.stopPropagation();
														toggleNotificationsSilentSetting();
													}}
													title={nu.focusDnd(notificationsSilent)}
												>
													<MoonIcon />
												</button>
												{batteryDetails?.present ? (
													<button
														className={`cc-circular-btn ${batterySaverEnabled ? "active" : ""}`}
														onClick={(e) => {
															e.stopPropagation();
															openBatterySaverSettings();
														}}
														title={nu.energySaver(batterySaverEnabled)}
													>
														<BatterySaverIcon />
													</button>
												) : (
													<button
														className={`cc-circular-btn ${keepAwakeEnabled ? "active" : ""}`}
														onClick={(e) => {
															e.stopPropagation();
															toggleKeepAwake();
														}}
														title={nu.keepAwake(keepAwakeEnabled)}
													>
														<KeepAwakeIcon />
													</button>
												)}
												{dockEnabled ? (
													<button
														className="cc-circular-btn"
														onClick={(e) => {
															e.stopPropagation();
															openSystemTray(e);
														}}
														title={nu.systemTray}
													>
														<TrayIcon />
													</button>
												) : (
													<button
														className="cc-circular-btn"
														onClick={(e) => {
															e.stopPropagation();
															setNotchPanelMode("clipboard");
														}}
														title={nu.smartClipboard}
													>
														<SmartClipboardIcon />
													</button>
												)}
												<button
													className="cc-circular-btn"
													onClick={(e) => {
														e.stopPropagation();
														setNotchPanelMode("notifications");
													}}
													onContextMenu={(e) => {
														e.preventDefault();
														e.stopPropagation();
														invoke("open_notification_center");
													}}
													title={nu.notificationsBtnTitle}
												>
													<BellIcon />
												</button>
												<button
													className="cc-circular-btn"
													onClick={(e) => {
														e.stopPropagation();
														openSettingsWindow();
													}}
													title={nu.zenithSettings}
												>
													<SettingsIcon />
												</button>
												<button
													className="cc-circular-btn"
													onClick={(e) => {
														e.stopPropagation();
														invoke("restart_zenith");
													}}
													title={nu.restartZenith}
												>
													<ReloadIcon />
												</button>
											</div>

											{/* Classic Sliders Area */}
											<div className="cc-classic-sliders-area">
												{/* Volume Slider */}
												<div className="cc-classic-slider-row">
													<div className="cc-classic-slider-label">
														<VolumeLowIcon style={{ opacity: 0.5 }} />
														<span>{nu.volume}</span>
													</div>
													<div className="cc-classic-slider-track">
														<input
															type="range"
															min="0"
															max="1"
															step="0.01"
															value={displayVolume}
															onChange={(e) => handleVolumeChange(parseFloat(e.target.value))}
															onPointerDown={(e) => e.stopPropagation()}
															onClick={(e) => e.stopPropagation()}
															className="cc-classic-input"
														/>
														<div
															className="cc-classic-fill"
															style={{ width: `${displayVolume * 100}%` }}
														/>
													</div>
													<span className="cc-classic-percentage">
														{Math.round(displayVolume * 100)}%
													</span>
												</div>

												{/* Brightness Slider */}
												<div className="cc-classic-slider-row">
													<div className="cc-classic-slider-label">
														<BrightnessLowIcon />
														<span>{nu.brightness}</span>
													</div>
													<div className="cc-classic-slider-track">
														<input
															type="range"
															min="0"
															max="100"
															step="1"
															value={currentBrightness}
															onChange={(e) => handleBrightnessChange(parseInt(e.target.value))}
															onPointerDown={(e) => e.stopPropagation()}
															onClick={(e) => e.stopPropagation()}
															className="cc-classic-input"
														/>
														<div
															className="cc-classic-fill"
															style={{ width: `${currentBrightness}%` }}
														/>
													</div>
													<span className="cc-classic-percentage">{currentBrightness}%</span>
												</div>
											</div>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Translator Card in Notch */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "translator" && notchTranslation && (
										<motion.div
											key="translator-notch-view"
											className={`translator-notch-content ${notchTranslation.error ? "is-error" : ""}`}
											dir="rtl"
											onClick={(e) => e.stopPropagation()}
											initial={{ opacity: 0, y: -4 }}
											animate={{ opacity: 1, y: 0 }}
											exit={{
												opacity: 0,
												filter: "blur(4px)",
												transition: { duration: 0.1 }
											}}
											transition={{ type: "spring", stiffness: 420, damping: 32 }}
										>
											{notchTranslation.status === "loading" ? (
												<div className="translator-notch-loading">
													<span className="translator-notch-spinner" />
													<span>{notchTranslation.title}</span>
												</div>
											) : (
												<>
													<div
														className={`translator-notch-body ${notchTranslation.error ? "error" : ""}`}
														style={{ fontSize: `${notchTranslation.fontSize}px` }}
														dir="auto"
													>
														{notchTranslation.text}
													</div>
													<div className="translator-notch-footer">
														<div className="translator-notch-title-wrap">
															<span className="translator-notch-dot" />
															<span className="translator-notch-title">{notchTranslation.title}</span>
														</div>
														<div className="translator-notch-actions">
															<button
																type="button"
																className="translator-notch-ghost-btn"
																onClick={dismissNotchTranslation}
																title={t.common.dismiss}
																aria-label={t.common.dismiss}
															>
																<X size={13} strokeWidth={2.2} />
															</button>
															<button
																type="button"
																className={`translator-notch-copy-btn ${notchTranslationCopied ? "copied" : ""}`}
																onClick={() => {
																	if (!notchTranslation.text) return;
																	invoke("translator_copy_text", { text: notchTranslation.text }).catch(() => {});
																	setNotchTranslationCopied(true);
																	window.setTimeout(() => setNotchTranslationCopied(false), 1600);
																}}
															>
																{notchTranslationCopied ? <Check size={12} strokeWidth={2.5} /> : <Copy size={11} />}
																<span>{notchTranslationCopied ? "تم النسخ" : "نسخ"}</span>
															</button>
														</div>
													</div>
													<div className="translator-notch-progress">
														<div
															className="translator-notch-progress-fill"
															style={{ width: `${notchTranslationRemainingPct}%` }}
														/>
													</div>
												</>
											)}
										</motion.div>
									)}
								</AnimatePresence>

								{/* Live Offline Voice-to-Text Bar */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "voice" && voiceOpen && voiceState && (
										<motion.div
											key="voice-notch-view"
											initial={{ opacity: 0, scale: 0.92 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, scale: 0.92, transition: { duration: 0.12 } }}
											transition={{ type: "spring", stiffness: 460, damping: 32 }}
											style={{
												position: "absolute",
												inset: 0,
												display: "flex",
												alignItems: "center",
												justifyContent: "center",
												width: "100%",
												height: "100%"
											}}
										>
											<VoiceNotchBar
												state={voiceState}
												level={voiceLevel}
												onDismissError={() => {
													setVoiceState(null);
													setNotchPanelMode((prev) =>
														prev === "voice" ? restingModeRef.current : prev
													);
												}}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Converter Completion / Failure Card in Notch */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "converter" && notchConverterToast && (
										<motion.div
											key="converter-notch-view"
											className={`converter-notch-content is-${notchConverterToast.status} ${
												notchConverterToast.status === "completed" &&
												notchConverterToast.outputs.length > 0
													? "is-clickable"
													: ""
											}`}
											dir={dir}
											onClick={(e) => {
												e.stopPropagation();
												if (
													notchConverterToast.status === "completed" &&
													notchConverterToast.outputs.length > 0
												) {
													invoke("converter_open_output", {
														path: notchConverterToast.outputs[0]
													}).catch(() => {});
													dismissNotchConverterToast();
												}
											}}
											initial={{ opacity: 0, y: -4 }}
											animate={{ opacity: 1, y: 0 }}
											exit={{
												opacity: 0,
												filter: "blur(4px)",
												transition: { duration: 0.1 }
											}}
											transition={{ type: "spring", stiffness: 420, damping: 32 }}
										>
											<div className="converter-notch-row">
												<div className={`converter-notch-badge is-${notchConverterToast.status}`}>
													{notchConverterToast.status === "completed" ? (
														<CheckCircle2 size={15} strokeWidth={2.2} />
													) : (
														<AlertCircle size={15} strokeWidth={2.2} />
													)}
												</div>

												<div className="converter-notch-meta">
													<div className="converter-notch-title-row">
														<span className="converter-notch-title">
															{notchConverterToast.status === "completed"
																? nu.converterDone
																: nu.converterFailed}
														</span>
														{notchConverterToast.targetLabel && (
															<span className="converter-notch-format-pill" dir="ltr">
																{notchConverterToast.targetLabel}
															</span>
														)}
													</div>
													<div className="converter-notch-sub" dir="auto">
														{notchConverterToast.status === "completed"
															? notchConverterToast.outputs.length > 1
																? nu.converterFilesReady(notchConverterToast.outputs.length)
																: converterBaseName(
																		notchConverterToast.outputs[0] ??
																			notchConverterToast.inputs[0] ??
																			""
																	) || nu.converterFilesReady(1)
															: notchConverterToast.error ||
																converterBaseName(notchConverterToast.inputs[0] ?? "")}
													</div>
												</div>

												<div className="converter-notch-actions">
													{notchConverterToast.status === "completed" &&
														notchConverterToast.outputs.length > 0 && (
															<>
																<button
																	type="button"
																	className="converter-notch-open-btn"
																	onClick={(e) => {
																		e.stopPropagation();
																		invoke("converter_open_output", {
																			path: notchConverterToast.outputs[0]
																		}).catch(() => {});
																		dismissNotchConverterToast();
																	}}
																	title={nu.converterOpen}
																>
																	<span>{nu.converterOpen}</span>
																</button>
																<button
																	type="button"
																	className="converter-notch-ghost-btn"
																	onClick={(e) => {
																		e.stopPropagation();
																		invoke("converter_open_output", {
																			path: notchConverterToast.outputs[0],
																			revealInFolder: true
																		}).catch(() => {});
																		dismissNotchConverterToast();
																	}}
																	title={nu.converterReveal}
																	aria-label={nu.converterReveal}
																>
																	<FolderOpen size={13} strokeWidth={2} />
																</button>
															</>
														)}
													<button
														type="button"
														className="converter-notch-ghost-btn"
														onClick={(e) => {
															e.stopPropagation();
															dismissNotchConverterToast();
														}}
														title={t.common.dismiss}
														aria-label={t.common.dismiss}
													>
														<X size={13} strokeWidth={2.2} />
													</button>
												</div>
											</div>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Calendar & Timer Split View */}
								<AnimatePresence>
									{!showAthanBanner && settingsCalendarEnabled && isCalendarMode && (
										<motion.div
											className="calendar-timer-content split-view"
											dir={dir}
											onClick={(e) =>
												e.stopPropagation()
											} /* Block mode switches when clicking inside */
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<div className="calendar-column">
												<Calendar />
											</div>

											<div className="timer-column">
												<div className={`timer-section-new state-${timerState}`}>
													<div className="timer-main">
														<div className="timer-status">
															{isEditingTimer
																? nu.timerSetDuration
																: isTimerFinished
																	? nu.timerTimesUp
																	: timerEndTime
																		? timerState === "paused"
																			? nu.timerPausedEnds(timerEndTime)
																			: nu.timerEnds(timerEndTime)
																		: nu.timerClickToEdit}
														</div>

														<div className={`timer-clock-row ${isEditingTimer ? "editing" : ""}`}>
															<div
																className={`timer-clock ${isEditingTimer && !timerEditValid ? "invalid" : ""}`}
																onClick={beginTimerEdit}
																title={isTimerRunning ? undefined : nu.timerClickToEdit}
															>
																{minuteDigitItems.map(({ digit, key }) => (
																	<RollDigit key={key} value={digit} compact={clockCompact} />
																))}
																<span className="timer-colon">:</span>
																{secondDigitItems.map(({ digit, key }) => (
																	<RollDigit key={key} value={digit} compact={clockCompact} />
																))}
															</div>
															<span className="timer-edit-underline" aria-hidden="true" />
															{isEditingTimer && (
																<input
																	ref={timerInputRef}
																	className="timer-edit-input"
																	type="text"
																	inputMode="numeric"
																	aria-label={nu.timerAriaLabel}
																	value={formatTimerDigits(timerEditDigits)}
																	onChange={(e) =>
																		setTimerEditDigits(
																			e.target.value.replace(/\D/g, "").slice(0, 5)
																		)
																	}
																	onKeyDown={(e) => {
																		if (e.key === "Enter") commitTimerEdit(true);
																	}}
																	onBlur={() => commitTimerEdit(false)}
																	onWheel={(e) => e.stopPropagation()}
																/>
															)}
														</div>
													</div>

													<div className="timer-controls-row">
														<span className="timer-controls-spacer" aria-hidden="true" />
														<button
															onClick={handlePrimaryTimerAction}
															onMouseDown={(e) => e.preventDefault()}
															className="timer-btn-play"
															title={primaryTimerLabel}
														>
															{isTimerRunning ? (
																<Pause size={14} strokeWidth={2} fill="currentColor" />
															) : (
																<Play size={14} strokeWidth={2} fill="currentColor" />
															)}
															<span>{primaryTimerLabel}</span>
														</button>
														<button
															onClick={resetTimer}
															className="timer-btn-reset"
															disabled={timerSeconds === 0 && !isTimerFinished}
															title={nu.timerReset}
														>
															<RotateCcw size={14} strokeWidth={2.5} />
														</button>
													</div>

													<div className="timer-preset-group">
														{[5, 15, 25, 50].map((mins) => (
															<button
																key={mins}
																onClick={() => startTimer(mins * 60)}
																className={`timer-preset-segment ${lastDurationSeconds === mins * 60 && !isTimerFinished ? "active" : ""}`}
															>
																{mins}m
															</button>
														))}
													</div>
												</div>
											</div>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Prayer Times Split View */}
								<AnimatePresence>
									{settingsPrayerEnabled && notchPanelMode === "prayer" && !showAthanBanner && (
										<motion.div
											key="prayer-view"
											className="prayer-content-wrapper"
											onClick={(e) => e.stopPropagation()}
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<PrayerTimesPanel timeFormat24h={timeFormat24h} prayerData={prayerTimes} />
										</motion.div>
									)}
								</AnimatePresence>

								{/* Tasks & Notes Panel */}
								<AnimatePresence>
									{tasksConfig.enabled && notchPanelMode === "tasks" && !showAthanBanner && (
										<motion.div
											key="tasks-view"
											className="tasks-notch-wrapper"
											onClick={(e) => e.stopPropagation()}
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<TasksNotchPanel
												config={tasksConfig}
												onPinChange={setNotchPinned}
												onRememberSubTab={rememberTasksSubTab}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* AI Chat Panel */}
								<AnimatePresence>
									{aiChatConfig.enabled && notchPanelMode === "ai-chat" && !showAthanBanner && (
										<motion.div
											key="ai-chat-view"
											className="ai-chat-notch-wrapper"
											onClick={(e) => e.stopPropagation()}
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											<AiChatNotchPanel
												config={aiChatConfig}
												pendingDropPaths={pendingAiDropPaths}
												onConsumePendingDrop={consumePendingAiDrop}
												pendingText={pendingAiText}
												onConsumePendingText={consumePendingAiText}
												isDragHovering={isDragHovering}
												onPinChange={setNotchPinned}
											/>
										</motion.div>
									)}
								</AnimatePresence>

								{/* Automations Panel */}
								<AnimatePresence>
									{settingsAutomationsEnabled &&
										notchPanelMode === "automations" &&
										isOpen &&
										!showAthanBanner && (
											<motion.div
												key="automations-view"
												className="auto-notch-wrapper"
												onClick={(e) => e.stopPropagation()}
												initial={{ opacity: 0, y: 6 }}
												animate={{ opacity: 1, y: 0 }}
												exit={{ opacity: 0, y: -4 }}
												transition={{ duration: 0.16 }}
											>
												<AutomationsNotchPanel onPinChange={setNotchPinned} />
											</motion.div>
										)}
								</AnimatePresence>

								{/* Smart Clipboard History Panel */}
								<AnimatePresence>
									{settingsClipboardEnabled &&
										notchPanelMode === "clipboard" &&
										!showAthanBanner && (
											<motion.div
												key="clipboard-view"
												className="clipboard-panel-wrapper"
												onClick={(e) => e.stopPropagation()}
												initial={{ opacity: 0 }}
												animate={{ opacity: 1 }}
												exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
												transition={{ type: "spring", stiffness: 400, damping: 30 }}
											>
												<ClipboardNotchPanel
													onPinChange={setNotchPinned}
													onSendToAiText={(text) => {
														setPendingAiText(text);
														setIsOpen(true);
														setNotchPanelMode("ai-chat");
													}}
													onSendToAiImage={(path) => {
														setPendingAiDropPaths([path]);
														setIsOpen(true);
														setNotchPanelMode("ai-chat");
													}}
												/>
											</motion.div>
										)}
								</AnimatePresence>

								{/* Shelf Panel */}
								<AnimatePresence>
									{!showAthanBanner && notchPanelMode === "shelf" && (
										<motion.div
											className={`shelf-content${lanDropSession || onlineShareResult ? " is-landrop" : ""}`}
											dir={dir}
											onClick={(e) => e.stopPropagation()}
											onWheel={handleShelfWheel}
											initial={{ opacity: 0 }}
											animate={{ opacity: 1 }}
											exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
											transition={{ type: "spring", stiffness: 400, damping: 30 }}
										>
											{shelfNotice && <div className="shelf-notice">{shelfNotice}</div>}
											{onlineShareStatus && !onlineShareResult && (
												<div className="shelf-notice">{onlineShareStatus}</div>
											)}
											{onlineShareError && !onlineShareResult && (
												<div className="shelf-notice">{onlineShareError}</div>
											)}
											{lanDropError && !lanDropSession && (
												<div className="shelf-notice">{lanDropError}</div>
											)}
											{onlineShareResult && onlineShareSvg ? (
												<div className="shelf-landrop-card">
													<div className="shelf-landrop-qr-wrap">
														<svg
															className="shelf-landrop-qr"
															viewBox={`0 0 ${onlineShareSvg.viewBoxSize} ${onlineShareSvg.viewBoxSize}`}
															shapeRendering="crispEdges"
														>
															<rect
																width={onlineShareSvg.viewBoxSize}
																height={onlineShareSvg.viewBoxSize}
																fill="#ffffff"
															/>
															<path d={onlineShareSvg.path} fill="#090b10" />
														</svg>
													</div>
													<div className="shelf-landrop-info">
														<div className="shelf-landrop-head">
															<span className="shelf-landrop-title">
																<span className="shelf-landrop-dot" />
																{nu.shelfOnlineShareTitle}
															</span>
															<span className="shelf-landrop-ttl">
																{onlineShareResult.expires_label === "live"
																	? nu.shelfOnlineShareLive
																	: onlineShareResult.expires_label}
															</span>
														</div>
														<div className="shelf-landrop-sub">
															{onlineShareResult.provider === "tunnel"
																? nu.shelfOnlineShareTunnelDesc
																: onlineShareResult.provider === "temp"
																	? nu.shelfOnlineShareTempDesc
																	: nu.shelfOnlineShareCustomDesc}
														</div>
														<button
															type="button"
															className="shelf-landrop-url"
															title={onlineShareResult.url}
															onClick={(e) => {
																e.stopPropagation();
																void writeText(onlineShareResult.url);
																setOnlineShareCopied(true);
																window.setTimeout(() => setOnlineShareCopied(false), 1500);
															}}
														>
															{onlineShareResult.url}
														</button>
														<div className="shelf-landrop-actions">
															<button
																type="button"
																className="shelf-landrop-btn is-primary"
																onClick={(e) => {
																	e.stopPropagation();
																	void writeText(onlineShareResult.url);
																	setOnlineShareCopied(true);
																	window.setTimeout(() => setOnlineShareCopied(false), 1500);
																}}
															>
																<span className="shelf-landrop-btn-label">
																	{onlineShareCopied
																		? nu.shelfLanDropCopied
																		: nu.shelfLanDropCopyUrl}
																</span>
																<span className="shelf-landrop-btn-icon" aria-hidden="true">
																	{onlineShareCopied ? <Check size={14} /> : <Copy size={14} />}
																</span>
															</button>
															<button
																type="button"
																className="shelf-landrop-btn is-stop"
																onClick={(e) => {
																	e.stopPropagation();
																	void stopOnlineShare();
																}}
															>
																<span className="shelf-landrop-btn-label">
																	{onlineShareResult.is_live_tunnel
																		? nu.shelfLanDropStop
																		: nu.shelfOnlineShareClose}
																</span>
																<span className="shelf-landrop-btn-icon" aria-hidden="true">
																	<X size={15} />
																</span>
															</button>
														</div>
													</div>
												</div>
											) : lanDropSession && lanDropSvg ? (
												<div className="shelf-landrop-card">
													<div className="shelf-landrop-qr-wrap">
														<svg
															className="shelf-landrop-qr"
															viewBox={`0 0 ${lanDropSvg.viewBoxSize} ${lanDropSvg.viewBoxSize}`}
															shapeRendering="crispEdges"
														>
															<rect
																width={lanDropSvg.viewBoxSize}
																height={lanDropSvg.viewBoxSize}
																fill="#ffffff"
															/>
															<path d={lanDropSvg.path} fill="#090b10" />
														</svg>
													</div>
													<div className="shelf-landrop-info">
														<div className="shelf-landrop-head">
															<span className="shelf-landrop-title">
																<span className="shelf-landrop-dot" />
																{nu.shelfLanDropTitle}
															</span>
															<span className="shelf-landrop-ttl">
																{lanDropConnected
																	? nu.shelfLanDropConnected
																	: `${Math.floor(lanDropRemaining / 60)}:${String(lanDropRemaining % 60).padStart(2, "0")}`}
															</span>
														</div>
														<div className="shelf-landrop-sub">
															{nu.shelfLanDropSubtitle(lanDropSession.file_count)}
														</div>
														<button
															type="button"
															className="shelf-landrop-url"
															title={lanDropSession.url}
															onClick={(e) => {
																e.stopPropagation();
																void writeText(lanDropSession.url);
																setLanDropCopied(true);
																window.setTimeout(() => setLanDropCopied(false), 1500);
															}}
														>
															{lanDropSession.ip}:{lanDropSession.port}
														</button>
														<div className="shelf-landrop-actions">
															<button
																type="button"
																className="shelf-landrop-btn is-primary"
																onClick={(e) => {
																	e.stopPropagation();
																	void writeText(lanDropSession.url);
																	setLanDropCopied(true);
																	window.setTimeout(() => setLanDropCopied(false), 1500);
																}}
															>
																<span className="shelf-landrop-btn-label">
																	{lanDropCopied
																		? nu.shelfLanDropCopied
																		: nu.shelfLanDropCopyUrl}
																</span>
																<span className="shelf-landrop-btn-icon" aria-hidden="true">
																	{lanDropCopied ? <Check size={14} /> : <Copy size={14} />}
																</span>
															</button>
															<button
																type="button"
																className="shelf-landrop-btn is-stop"
																onClick={(e) => {
																	e.stopPropagation();
																	void stopLanDrop();
																}}
															>
																<span className="shelf-landrop-btn-label">
																	{nu.shelfLanDropStop}
																</span>
																<span className="shelf-landrop-btn-icon" aria-hidden="true">
																	<X size={15} />
																</span>
															</button>
														</div>
													</div>
												</div>
											) : shelfItems.length === 0 ? (
												<div className="shelf-empty">
													<span>{nu.shelfEmpty}</span>
													<div className="shelf-empty-actions">
														<button
															type="button"
															className="shelf-landrop-trigger"
															disabled={lanDropLoading || onlineShareLoading}
															onClick={(e) => {
																e.stopPropagation();
																void startLanDrop();
															}}
														>
															<Wifi size={13} />
															<span>{nu.shelfLanDropBtn}</span>
														</button>
														<button
															type="button"
															className="shelf-landrop-trigger"
															disabled={onlineShareLoading || lanDropLoading}
															onClick={(e) => {
																e.stopPropagation();
																void pickAndStartOnlineShare();
															}}
														>
															<Globe size={13} />
															<span>
																{onlineShareLoading
																	? nu.shelfOnlineShareWorking
																	: nu.shelfOnlineShareBtn}
															</span>
														</button>
													</div>
												</div>
											) : (
												<>
													<div className="shelf-header-bar">
														<button
															type="button"
															className={`shelf-landrop-trigger is-pill-expand is-expand-left${lanDropLoading ? " is-expanded" : ""}`}
															disabled={lanDropLoading || onlineShareLoading}
															title={nu.shelfLanDropBtn}
															onClick={(e) => {
																e.stopPropagation();
																void startLanDrop();
															}}
														>
															<Wifi size={14} />
															<span className="shelf-trigger-label" dir={dir}>{nu.shelfLanDropBtn}</span>
														</button>
														<button
															type="button"
															className={`shelf-landrop-trigger is-pill-expand is-expand-right${onlineShareLoading ? " is-expanded" : ""}`}
															disabled={onlineShareLoading || lanDropLoading}
															title={nu.shelfOnlineShareBtn}
															onClick={(e) => {
																e.stopPropagation();
																void startOnlineShare();
															}}
														>
															<Globe size={14} />
															<span className="shelf-trigger-label" dir={dir}>
																{onlineShareLoading
																	? nu.shelfOnlineShareWorking
																	: nu.shelfOnlineShareBtn}
															</span>
														</button>
													</div>
													<div
														className={`shelf-items-grid ${shelfOverflowing ? "overflowing" : ""}`}
														ref={shelfGridRef}
													>
													<AnimatePresence mode="popLayout" onExitComplete={measureShelfOverflow}>
														{shelfItems.map((item) => {
															const preview = item.path ? shelfThumbs[item.path] : undefined;
															const thumb = preview?.thumb;
															return (
																<motion.div
																	key={item.id}
																	layout
																	initial={
																		shelfNewIdsRef.current.has(item.id)
																			? { opacity: 0, scale: 0.82 }
																			: false
																	}
																	animate={{ opacity: 1, scale: 1 }}
																	exit={{
																		opacity: 0,
																		scale: 0.82,
																		transition: { duration: 0.16, ease: "easeOut" }
																	}}
																	transition={{
																		type: "spring",
																		stiffness: 520,
																		damping: 38,
																		mass: 0.7
																	}}
																	className={`shelf-tile ${item.type === "text" || (!thumb && preview?.text) ? "is-text" : ""} ${item.source === "lan-drop" ? "is-received" : ""}`}
																	title={
																		item.type === "text" ? item.text?.slice(0, 1000) : item.path
																	}
																	onPointerDown={(e) => handleShelfPointerDown(e, item)}
																	onPointerMove={(e) => handleShelfPointerMove(e, item)}
																	onClick={(e) => handleShelfTileClick(e, item)}
																>
																	<div className="shelf-tile-preview">
																		{item.source === "lan-drop" && (
																			<span className="shelf-tile-received-badge">{nu.shelfLanDropReceivedBadge}</span>
																		)}
																		{item.type === "text" ? (
																			<div className="shelf-tile-text">
																				<Type
																					size={11}
																					strokeWidth={2}
																					className="shelf-tile-text-icon"
																				/>
																				<span className="shelf-tile-text-body">{item.text}</span>
																			</div>
																		) : !thumb && preview?.text ? (
																			// A document or text file: its opening text,
																			// marked with its type's icon.
																			<div className="shelf-tile-text">
																				<ShelfTypeIcon
																					name={item.name}
																					folder={false}
																					size={11}
																					className="shelf-tile-text-icon"
																				/>
																				<span className="shelf-tile-text-body">{preview.text}</span>
																			</div>
																		) : (
																			<>
																				<div className="shelf-tile-placeholder">
																					{preview && !thumb ? (
																						<ShelfTypeIcon
																							name={item.name}
																							folder={preview.folder}
																						/>
																					) : null}
																				</div>
																				{thumb ? (
																					<img src={thumb} alt="" draggable={false} />
																				) : null}
																			</>
																		)}
																	</div>
																	<span className="shelf-tile-name">
																		{item.type === "text"
																			? nu.shelfTextChars(item.text?.length ?? 0)
																			: item.name}
																	</span>
																	{item.source === "lan-drop" && item.path && (
																		<button
																			className="shelf-tile-reveal"
																			title={nu.shelfLanDropRevealTitle}
																			onClick={(e) => {
																				e.stopPropagation();
																				void invoke("lan_drop_reveal", { path: item.path }).catch(() => {});
																			}}
																		>
																			<FolderOpen size={11} strokeWidth={2.3} />
																		</button>
																	)}
																	<button
																		className="shelf-tile-remove"
																		title={nu.shelfRemoveTitle}
																		onClick={(e) => {
																			e.stopPropagation();
																			removeShelfItem(item.id);
																		}}
																	>
																		<X size={11} strokeWidth={2.5} />
																	</button>
																</motion.div>
															);
														})}
													</AnimatePresence>
													</div>
												</>
											)}
										</motion.div>
									)}
								{showNotchNav && notchNavPosition === "integrated" && (
									<NotchNavBar
										position="integrated"
										activeMode={notchPanelMode}
										items={navItems}
										onSelect={handleNavSelect}
										dir={dir}
									/>
								)}
								</AnimatePresence>
							</motion.div>
						)}
					</AnimatePresence>
				</motion.div>
				{showNotchNav && notchNavPosition !== "integrated" && (
					<NotchNavBar
						position={notchNavPosition}
						activeMode={notchPanelMode}
						items={navItems}
						onSelect={handleNavSelect}
						dir={dir}
						railRef={navRailRef}
						onMouseEnter={() => setIsNotchHovered(true)}
						onMouseLeave={() => setIsNotchHovered(false)}
						style={{
							top: pillTargetY + pillTargetHeight / 2,
							transform: "translateY(-50%)"
						}}
					/>
				)}
				{notchPosition === "center" ? (
					<>
						{/* The shelf's items, as a bubble on the left of the collapsed pill */}
						<AnimatePresence onExitComplete={() => reportNotchRect.current()}>
							{renderShelfBubble(false)}
						</AnimatePresence>
						{/* Music in its own bubble while a timer holds the collapsed pill */}
						<AnimatePresence onExitComplete={() => reportNotchRect.current()}>
							{renderMusicBubble(false)}
						</AnimatePresence>
					</>
				) : (
					<div
						className={`activity-bubble-cluster ${
							notchPosition === "left" ? "is-right" : "is-left"
						} ${notchFloating ? "is-floating" : ""}`}
					>
						<AnimatePresence onExitComplete={() => reportNotchRect.current()}>
							{renderShelfBubble(true)}
							{renderMusicBubble(true)}
						</AnimatePresence>
					</div>
				)}
				</div>
			</div>
		</div>
	);
}

function Calendar() {
	const { t, lang } = useI18n();
	const [date] = useState(new Date());

	const daysInMonth = (year: number, month: number) => new Date(year, month + 1, 0).getDate();
	const firstDayOfMonth = (year: number, month: number) => new Date(year, month, 1).getDay();

	const currentMonth = date.getMonth();
	const currentYear = date.getFullYear();
	const monthName = date.toLocaleString(lang === "ar" ? "ar-EG" : "en-US", { month: "long" });

	const totalDays = daysInMonth(currentYear, currentMonth);
	const startDay = firstDayOfMonth(currentYear, currentMonth);
	const days = [];

	// Padding for start of month
	for (let i = 0; i < startDay; i++) {
		days.push(<div key={`empty-${i}`} className="calendar-day empty" />);
	}

	// Actual days
	const today = new Date().getDate();
	const isCurrentMonth =
		new Date().getMonth() === currentMonth && new Date().getFullYear() === currentYear;

	for (let i = 1; i <= totalDays; i++) {
		days.push(
			<div key={i} className={`calendar-day ${isCurrentMonth && i === today ? "today" : ""}`}>
				{i}
			</div>
		);
	}

	return (
		<div className="calendar-container">
			<div className="calendar-header">
				<span className="month-year">
					{monthName} {currentYear}
				</span>
			</div>
			<div className="calendar-grid">
				{t.notchUi.calendarWeekdays.map((d, i) => (
					<div key={`${d}-${i}`} className="day-name">
						{d}
					</div>
				))}
				{days}
			</div>
		</div>
	);
}

function BluetoothIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M6.5 6.5l11 11L12 23V1l5.5 5.5-11 11" />
		</svg>
	);
}

function SettingsIcon() {
	return (
		<svg
			width="14"
			height="14"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
			style={{ opacity: 0.9 }}
		>
			<circle cx="12" cy="12" r="3" />
			<path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
		</svg>
	);
}

function BrightnessLowIcon() {
	return (
		<svg
			width="12"
			height="12"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2"
			strokeLinecap="round"
			strokeLinejoin="round"
			style={{ opacity: 0.5 }}
		>
			<circle cx="12" cy="12" r="5" fill="currentColor" />
		</svg>
	);
}

function MoonIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" />
		</svg>
	);
}

function DockIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<rect x="2" y="14" width="20" height="8" rx="2" />
			<line x1="6" y1="18" x2="6.01" y2="18" strokeWidth="3.5" strokeLinecap="round" />
			<line x1="10" y1="18" x2="10.01" y2="18" strokeWidth="3.5" strokeLinecap="round" />
			<line x1="14" y1="18" x2="14.01" y2="18" strokeWidth="3.5" strokeLinecap="round" />
			<line x1="18" y1="18" x2="18.01" y2="18" strokeWidth="3.5" strokeLinecap="round" />
		</svg>
	);
}

function NotchIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M4 3h16a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z" />
			<path d="M9 9v4a2 2 0 0 0 2 2h2a2 2 0 0 0 2-2V9" />
		</svg>
	);
}

function BellIcon() {
	return (
		<svg
			width="14"
			height="14"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9z" />
			<path d="M13.73 21a2 2 0 0 1-3.46 0" />
		</svg>
	);
}

function ReloadIcon() {
	return (
		<svg
			width="14"
			height="14"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="2.5"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
		</svg>
	);
}

function BatterySaverIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="1.75"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<rect x="2" y="7" width="17" height="10" rx="2.5" />
			<path d="M21 10.5v3" />
			<path d="M11 10l-1.5 2h3L11 14" />
		</svg>
	);
}

function KeepAwakeIcon() {
	return (
		<svg
			width="18"
			height="18"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="1.8"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M17 8h1a4 4 0 1 1 0 8h-1" />
			<path d="M3 8h14v9a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z" />
			<line x1="6" y1="2" x2="6" y2="4" />
			<line x1="10" y1="2" x2="10" y2="4" />
			<line x1="14" y1="2" x2="14" y2="4" />
		</svg>
	);
}

function SmartClipboardIcon() {
	return (
		<svg
			width="17"
			height="17"
			viewBox="0 0 24 24"
			fill="none"
			stroke="currentColor"
			strokeWidth="1.8"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<rect width="8" height="4" x="8" y="2" rx="1" ry="1" />
			<path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" />
			<path d="M9 14h6" />
			<path d="M9 10h6" />
		</svg>
	);
}

export default App;
