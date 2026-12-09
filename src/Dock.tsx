import { useState, useEffect, useLayoutEffect, useMemo, useRef, memo, type CSSProperties } from "react";
import { motion, AnimatePresence, Reorder } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import "./Dock.css";

const currentWindow = getCurrentWebviewWindow();
import { EdgeSurface } from "./components/EdgeSurface";
import { DockFixedWings } from "./dock/components/DockFixedWings";
import { initTheme } from "./theme";
import {
	settingsStore,
	subscribeTauriSettingsSync,
	useSetting
} from "./settings/settingsStore";
import { reloadIfMirrorWasStale } from "./hooks/settingsMirror";
import { useI18n } from "./i18n";

import {
	matchesPackagedExecutable,
	mergeTrayApps,
	selectDockTrayApps,
	type AppInfo,
	type TrayApp
} from "./dockApps";
import { driveLetter, hideDrive, removeCustomFolder, type DockExtra } from "./dockExtras";
import {
	addAppToStack,
	deleteDockStack,
	parseDockSpacers,
	parseDockStacks,
	removeAppFromStack,
	serializeDockSpacers,
	serializeDockStacks,
	toggleDockSpacer
} from "./dock/dockStacks";
import { createRegionSender, measureElements, padRect, type RegionRect } from "./windowRegion";

// Host processes (Edge/Chrome/Brave/ApplicationFrameHost) run every PWA/UWP
// window, so their window title must be part of their identity — otherwise two
// PWAs running under the same browser collapse into a single dock item.
const HOST_PROCESSES = ["msedge.exe", "chrome.exe", "brave.exe", "applicationframehost.exe"];
export function isBrowserHost(path: string) {
	const p = path.toLowerCase();
	return HOST_PROCESSES.some((host) => p.includes(host));
}

// Stable identity for a dock item.
export function appIdentity(p: string, executable?: string, name?: string) {
	if (!p) return "";
	const normalized = p.toLowerCase().replace(/\\/g, "/");
	// Shell application ids (AUMIDs) and bare names are unique on their own.
	if (!normalized.includes("/")) return normalized;
	if (name && isBrowserHost(normalized)) {
		return `${normalized}:${name.toLowerCase()}`;
	}
	if (executable) return `${normalized}:${executable.toLowerCase()}`;
	return normalized;
}

const itemKey = (app: AppInfo) => appIdentity(app.path, app.executable, app.name);

// WinEvent notifications can arrive for windows that do not change the dock.
// Keep the existing array when its visible content is identical so Framer
// Motion does not restart dock layout work on every notification.
function sameRunningApps(left: AppInfo[], right: AppInfo[]): boolean {
	return (
		left.length === right.length &&
		left.every((app, index) => {
			const next = right[index];
			return (
				app.name === next.name &&
				app.path === next.path &&
				app.icon === next.icon &&
				app.is_running === next.is_running &&
				app.is_background === next.is_background &&
				app.hwnd === next.hwnd &&
				app.executable === next.executable &&
				(app.tray_ids?.join("\0") ?? "") === (next.tray_ids?.join("\0") ?? "") &&
				JSON.stringify(app.all_hwnds ?? []) === JSON.stringify(next.all_hwnds ?? [])
			);
		})
	);
}

// Fuzzy identity: a running window and its installed/pinned entry often carry
// different paths (exe vs .lnk vs AUMID), so exact keys miss and the same app
// looks pinnable twice. Mirrors the dock list's own pinned↔running matching.
export function isSameApp(a: AppInfo, b: AppInfo): boolean {
	if (!a.path || !b.path) return false;
	if (itemKey(a) === itemKey(b)) return true;
	if (matchesPackagedExecutable(a, b)) return true;
	// Browser hosts run many apps under one exe — only the full identity
	// (which folds in the window/AUMID name) can match those.
	if (isBrowserHost(a.path) || isBrowserHost(b.path)) return false;
	const aId = isIdentifier(a.path);
	const bId = isIdentifier(b.path);
	// Two opaque shell ids match only exactly (checked above).
	if (aId && bId) return false;
	if (aId !== bId) {
		// One side is a shell id (AUMID), the other a file path. AUMIDs embed
		// the product name (ZedIndustries.Zed, com.squirrel.Figma.Figma), so
		// match on overlapping display names plus id/stem cross-containment.
		// This is the common shape: installed entries come from the AppsFolder
		// scan (AUMID) while pinned entries are exe/.lnk paths.
		const fileSide = aId ? b : a;
		const idLower = (aId ? a : b).path.toLowerCase();
		const na = a.name.toLowerCase();
		const nb = b.name.toLowerCase();
		if (na !== nb && !na.includes(nb) && !nb.includes(na)) return false;
		const stem = (fileSide.executable?.toLowerCase() || fileOf(fileSide.path)).replace(
			/\.(exe|lnk)$/,
			""
		);
		return stem.length >= 3 && idLower.includes(stem);
	}
	if (appIdentity(a.path) === appIdentity(b.path)) return true;
	const normExe = (s: string) => (s.endsWith(".exe") ? s : `${s}.exe`);
	const aExe = a.executable?.toLowerCase() || fileOf(a.path);
	const bExe = b.executable?.toLowerCase() || fileOf(b.path);
	if (!aExe || !bExe) return false;
	return normExe(aExe) === normExe(bExe);
}

const fileOf = (p: string) =>
	(p.split("/").pop()?.split("\\").pop()?.toLowerCase() || "").replace(/\.lnk$/, "");

// Shell application ids (AUMIDs) identify one specific app; two different PWAs
// running in the same browser must never be matched by their shared exe name.
const isIdentifier = (p: string) => !p.includes("/") && !p.includes("\\");

// Resolve the configured start-button icon to a public asset, or to the data
// URI of a user-uploaded icon (stored with a "custom:" prefix).
// Task View's glyph: a window in front of another, as on the taskbar.
function TaskViewIcon() {
	return (
		<svg viewBox="0 0 24 24" fill="none" strokeWidth="1.8" strokeLinecap="round">
			<rect x="3.5" y="7.5" width="13" height="13" rx="3" />
			<path d="M8 3.5h9.5a3 3 0 0 1 3 3V16" />
		</svg>
	);
}

function resolveStartIcon(startIcon: string): string {
	if (startIcon === "zenith-holographic") return "/zenith-color-1-holographic.svg";
	if (startIcon === "zenith-emerald") return "/zenith-color-2-emerald.svg";
	if (startIcon === "zenith-gold") return "/zenith-color-3-gold.svg";
	if (startIcon === "zenith-iznik-blue") return "/zenith-color-4-iznik-blue.svg";
	if (startIcon === "zenith-midnight-gold") return "/zenith-color-5-midnight-gold.svg";
	if (startIcon === "zenith-ivory-emerald") return "/zenith-color-6-ivory-emerald.svg";
	if (startIcon === "windows") return "/windows-11.png";
	if (startIcon.startsWith("custom:")) return startIcon.slice("custom:".length);
	return "/zenith-white-no-bg-nosmile.svg";
}

// Stable module-level constants so object references never change between renders,
// preventing Framer Motion from re-triggering animations on every re-render.
const ITEM_ENTRY_TRANSITION = {
	opacity: { duration: 0.15, delay: 0.15 },
	scale: { type: "spring" as const, stiffness: 400, damping: 25, delay: 0.15 }
};
const ITEM_INITIAL = { opacity: 0, scale: 0 };
const ITEM_ANIMATE = { opacity: 1, scale: 1 };
const ITEM_EXIT = { opacity: 0, scale: 0 };

// One dot per open window, capped at three.
function WindowDots({ count, background }: { count: number; background?: boolean }) {
	const { t } = useI18n();
	return (
		<div
			className="window-dots"
			role="img"
			aria-label={background ? t.dockUi.runningInBg : t.dockUi.openWindowsCount(count)}
		>
			{Array.from({ length: background ? 1 : Math.min(Math.max(count, 1), 3) }, (_, i) => (
				<div key={i} className={`active-indicator${background ? " background-indicator" : ""}`} />
			))}
		</div>
	);
}

const Dock = memo(function Dock() {
	const { t, dir } = useI18n();
	useEffect(() => {
		return initTheme();
	}, []);

	const [pinnedApps, setPinnedApps] = useState<AppInfo[]>([]);
	const [activeApps, setActiveApps] = useState<AppInfo[]>([]);
	const iconsRef = useRef<Record<string, string>>({});
	const [, setIconsTick] = useState(0);
	const dockMode = useSetting("zenith-dock-mode");
	const dockPosition = useSetting("zenith-dock-position");
	const isVertical = dockPosition === "left" || dockPosition === "right";
	const dockPreviewEnabled = useSetting("zenith-dock-preview-enabled");
	const dockIconOnly = useSetting("zenith-dock-icon-only");
	const dockSeparatorEnabled = useSetting("zenith-dock-separator-enabled");
	const dockAdaptive = useSetting("zenith-dock-adaptive");
	const dockFixedWings = useSetting("zenith-dock-fixed-wings");
	const dockWingTray = useSetting("zenith-dock-wing-tray");
	const dockWingMedia = useSetting("zenith-dock-wing-media");
	const dockFullWidth = useSetting("zenith-dock-full-width");
	const dockStacksEnabled = useSetting("zenith-dock-stacks-enabled");
	const dockDragDropOpen = useSetting("zenith-dock-drag-drop-open");
	const dockWindowActions = useSetting("zenith-dock-window-actions");
	const dockStacksRaw = useSetting("zenith-dock-stacks");
	const dockSpacersRaw = useSetting("zenith-dock-spacers");
	const dockStacks = useMemo(() => parseDockStacks(dockStacksRaw), [dockStacksRaw]);
	const dockSpacers = useMemo(() => parseDockSpacers(dockSpacersRaw), [dockSpacersRaw]);
	const [openStackId, setOpenStackId] = useState<string | null>(null);
	const [dropTargetKey, setDropTargetKey] = useState<string | null>(null);
	const dockIsolation = useSetting("zenith-dock-isolation");
	const [currentMonitorId, setCurrentMonitorId] = useState<string | null>(null);
	const dockTaskView = useSetting("zenith-dock-task-view");
	const startIcon = useSetting("zenith-start-icon");
	const dockExtrasPosition = useSetting("zenith-dock-extras-position");
	const dockExtrasDrives = useSetting("zenith-dock-extras-drives");
	const dockExtrasRecycleBin = useSetting("zenith-dock-extras-recycle-bin");
	const dockExtrasHiddenDrives = useSetting("zenith-dock-extras-hidden-drives");
	const dockExtrasFolders = useSetting("zenith-dock-extras-folders");
	const dockExtrasCustomFolders = useSetting("zenith-dock-extras-custom-folders");
	const [dockExtras, setDockExtras] = useState<DockExtra[]>([]);
	const [isMaximized, setIsMaximized] = useState(false);
	const [previewData, setPreviewData] = useState<{
		id: string;
		previews: { hwnd: number; title: string; image: string }[];
	} | null>(null);
	const [isDockHovered, setIsDockHovered] = useState(false);
	const [isEdgeHovered, setIsEdgeHovered] = useState(false);
	const [isOverlapped, setIsOverlapped] = useState(false);
	const [isVisible, setIsVisible] = useState(true);
	const [showAddPopup, setShowAddPopup] = useState(false);
	const [nativeMenuOpen, setNativeMenuOpen] = useState(false);
	const [contextMenu, setContextMenu] = useState<{
		x: number;
		y: number;
		app: AppInfo | null;
		extra?: DockExtra | null;
		taskView?: boolean;
	} | null>(null);
	const [activeSubmenu, setActiveSubmenu] = useState<string | null>(null);
	const [activeOrder, setActiveOrder] = useState<string[]>([]);
	const observedTrayPathsRef = useRef(new Set<string>());
	const [isDragging, setIsDragging] = useState(false);
	const [hoveredApp, setHoveredApp] = useState<string | null>(null);
	const [pressedApp, setPressedApp] = useState<string | null>(null);
	const [isReady, setIsReady] = useState(false);
	const [isImpacted, setIsImpacted] = useState(false);
	const [isExpanded, setIsExpanded] = useState(false);
	const [startupAnimating, setStartupAnimating] = useState(false);
	const [customIcons, setCustomIcons] = useState<Record<string, string>>({});
	const [toast, setToast] = useState<string | null>(null);
	const iconPickerTargetRef = useRef<string | null>(null);
	const toastTimerRef = useRef<any>(null);
	const dockRef = useRef<HTMLDivElement>(null);
	const [popupBottom, setPopupBottom] = useState(56);
	const pinnedItemsRef = useRef<AppInfo[]>([]);
	const handleAppClickRef = useRef<(app: AppInfo) => void>(() => {});
	const globalScale = useSetting("zenith-scale");
	const dockScale = useSetting("zenith-dock-scale");
	const dockIconSize = useSetting("zenith-dock-icon-size");
	const dockFloating = useSetting("zenith-dock-floating");
	const dockBottomOffset = useSetting("zenith-dock-bottom-offset");
	const scale = globalScale * dockScale;
	const dockBaseHeight = Math.max(56, dockIconSize + 20);
	const [viewportWidth, setViewportWidth] = useState(() => window.innerWidth);

	useEffect(() => {
		const onResize = () => setViewportWidth(window.innerWidth);
		window.addEventListener("resize", onResize);
		return () => window.removeEventListener("resize", onResize);
	}, []);

	useEffect(() => {
		const updateCurrentMonitor = async () => {
			try {
				const { currentMonitor } = await import("@tauri-apps/api/window");
				const mon = await currentMonitor();
				if (mon?.name) {
					setCurrentMonitorId(mon.name);
				}
			} catch (_) {}
		};
		updateCurrentMonitor();
		window.addEventListener("resize", updateCurrentMonitor);
		const interval = setInterval(updateCurrentMonitor, 3000);
		return () => {
			window.removeEventListener("resize", updateCurrentMonitor);
			clearInterval(interval);
		};
	}, []);

	const isCurrentlyHovered = isDockHovered || isEdgeHovered;
	const [interactionState, setInteractionState] = useState<"active" | "grace" | "none">("none");
	const [trayPopoverOpen, setTrayPopoverOpen] = useState(false);
	const [volumePopoverOpen, setVolumePopoverOpen] = useState(false);
	const [cachedTrayApps, setCachedTrayApps] = useState<TrayApp[]>([]);
	const isAnyInteraction =
		isCurrentlyHovered ||
		!!contextMenu ||
		showAddPopup ||
		nativeMenuOpen ||
		trayPopoverOpen ||
		volumePopoverOpen;

	const previewTimerRef = useRef<any>(null);
	const isPreviewHoveredRef = useRef(false);
	const hoveredAppRef = useRef<string | null>(null);

	useEffect(() => {
		if (isAnyInteraction) {
			setInteractionState("active");
		} else if (interactionState !== "none") {
			setInteractionState("grace");
			const timer = setTimeout(() => setInteractionState("none"), 800);
			return () => clearTimeout(timer);
		}
	}, [isAnyInteraction]);

	const isHidden =
		!startupAnimating &&
		((dockMode === "smart" && isOverlapped && interactionState === "none") ||
			(dockMode === "peek" && interactionState === "none"));

	// Adaptive mode (fixed dock only): stretch into a full-width taskbar while a
	// standard maximized window is in the foreground, so the reserved strip no
	// longer looks like a cut-out around the centered pill.
	const isAdaptive =
		dockPosition === "bottom" &&
		(dockFullWidth || (dockAdaptive && isMaximized)) &&
		dockMode === "fixed" &&
		isExpanded &&
		!isHidden &&
		isVisible;
	const showDockWings =
		dockPosition === "bottom" &&
		dockMode === "fixed" &&
		dockFixedWings &&
		isExpanded &&
		!isHidden &&
		isVisible;
	const isFloating = dockFloating && !isAdaptive;
	const floatingOffset = isFloating ? dockBottomOffset : 0;

	// Measure the dock pill when the popup opens; the card tucks ~14px
	// behind the pill (which paints above it), so the seam stays fused even
	// if the measurement is off by a few px at some scale.
	useEffect(() => {
		if (showAddPopup) {
			const h = dockRef.current?.getBoundingClientRect().height ?? 0;
			if (h > 0) {
				setPopupBottom(
					isFloating
						? (h + floatingOffset) / (scale || 1) + 8
						: h / (scale || 1) - 14
				);
			}
		}
	}, [showAddPopup, scale, floatingOffset, isFloating]);
	// Nearly full width — 24px margin per side at the visual (scaled) size.
	// Pre-transform: visual = width * scale, so width = (viewport - 48*scale) / scale.
	const adaptiveWidth = viewportWidth / scale;

	useEffect(() => {
		let cleared = false;

		const checkVisibility = async (): Promise<boolean> => {
			try {
				const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
				const visible = await getCurrentWebviewWindow().isVisible();
				if (visible) {
					setStartupAnimating(true);
					setIsReady(true);
					setTimeout(() => setIsImpacted(true), 280);
					setTimeout(() => setIsExpanded(true), 350);
					setTimeout(() => setStartupAnimating(false), 1500);
					return true;
				}
			} catch (_) {}
			return false;
		};

		// Keep polling until visible. Back off after initial startup to avoid
		// burning CPU with IPC calls when the dock is disabled or on inactive monitors.
		let attempts = 0;
		let slowInterval: ReturnType<typeof setInterval> | null = null;
		const interval = setInterval(async () => {
			if (cleared) return;
			attempts++;
			if (await checkVisibility()) {
				clearInterval(interval);
				cleared = true;
			} else if (attempts > 20) {
				clearInterval(interval);
				slowInterval = setInterval(async () => {
					if (cleared) return;
					if (await checkVisibility()) {
						if (slowInterval) clearInterval(slowInterval);
						cleared = true;
					}
				}, 3000);
			}
		}, 300);

		// Also attempt immediately
		checkVisibility().then((ok) => {
			if (ok) {
				clearInterval(interval);
				if (slowInterval) clearInterval(slowInterval);
				cleared = true;
			}
		});

		return () => {
			clearInterval(interval);
			if (slowInterval) clearInterval(slowInterval);
			cleared = true;
		};
	}, []);

	useEffect(() => {
		const updateRect = () => {
			if (dockRef.current) {
				const rect = dockRef.current.getBoundingClientRect();
				const hasPreview = !!previewData;
				const fullSpan = showDockWings || isAdaptive;
				const minBarHeight = fullSpan
					? Math.max(Math.round(rect.height), Math.round(dockBaseHeight * scale)) +
						(isFloating ? floatingOffset : 0)
					: Math.round(rect.height);
				const barTop = fullSpan
					? Math.min(Math.round(rect.y), window.innerHeight - minBarHeight)
					: Math.round(rect.y);
				invoke("update_dock_rect", {
					rect: {
						x: fullSpan ? 0 : Math.round(rect.x) - (hasPreview ? 500 : 0),
						y: barTop - (hasPreview ? 320 : 0),
						width: fullSpan
							? window.innerWidth
							: Math.round(rect.width) + (hasPreview ? 1000 : 0),
						height: minBarHeight + (hasPreview ? 320 : 0)
					}
				}).catch(() => {});
			}
		};

		updateRect();
		const settleTimer = setTimeout(updateRect, 260);
		window.addEventListener("resize", updateRect);
		const observer = new ResizeObserver(updateRect);
		if (dockRef.current) observer.observe(dockRef.current);

		return () => {
			clearTimeout(settleTimer);
			window.removeEventListener("resize", updateRect);
			observer.disconnect();
		};
	}, [
		pinnedApps,
		activeApps,
		isHidden,
		previewData,
		scale,
		dockBaseHeight,
		showDockWings,
		isAdaptive,
		isFloating,
		floatingOffset,
		dockPosition
	]);

	useEffect(() => {
		const unsubStoreSync = subscribeTauriSettingsSync();
		const init = async () => {
			const settings: any = await invoke("load_settings").catch(() => ({}));
			if (await reloadIfMirrorWasStale(settings)) return;
			if (settings) {
				settingsStore.hydrate(settings);
			}

			const pinned = await invoke<AppInfo[]>("load_pinned_apps");
			setPinnedApps(pinned.map((a) => ({ ...a, is_pinned: true })));
			pinned.forEach((app) => fetchIcon(app.path));

			// Warm the installed-apps cache in the background so the add-app
			// popup opens with data ready instead of waiting on the scan.
			invoke<AppInfo[]>("get_installed_apps").catch(() => {});

			// Load custom icons
			try {
				const icons = await invoke<Record<string, string>>("get_custom_icons");
				setCustomIcons(icons);
			} catch (_) {}
		};
		init();

		// The installed-apps scan finishes after the first load; pins saved under
		// their executable's name then get their Start menu name.
		const unlistenInstalledApps = listen("installed-apps-updated", async () => {
			try {
				const refreshed = await invoke<AppInfo[]>("load_pinned_apps");
				const names = new Map(refreshed.map((a) => [a.path, a.name]));
				setPinnedApps((prev) => {
					const next = prev.map((a) => ({ ...a, name: names.get(a.path) ?? a.name }));
					if (!next.some((a, i) => a.name !== prev[i].name)) return prev;
					// Pins are otherwise saved only when they change; keep the names.
					queueMicrotask(() => {
						invoke("save_pinned_apps", { apps: next }).catch(console.error);
					});
					return next;
				});
			} catch (_) {}
		});

		const unlistenOverlap = listen<boolean | { target?: string; overlapped: boolean }>("dock-overlap", (event) => {
			const payload = event.payload;
			if (typeof payload === "object" && payload !== null) {
				if (payload.target && payload.target !== currentWindow.label) {
					return;
				}
				setIsOverlapped(payload.overlapped);
			} else {
				setIsOverlapped(payload);
			}
		});

		const unlistenEdgeHover = listen<boolean | { target?: string; hovered: boolean }>("dock-edge-hover", (event) => {
			const payload = event.payload;
			if (typeof payload === "object" && payload !== null) {
				if (payload.target && payload.target !== currentWindow.label) {
					return;
				}
				setIsEdgeHovered(payload.hovered);
			} else {
				setIsEdgeHovered(payload);
			}
		});

		const unlistenVisibility = listen<boolean>("visibility-change", (event) => {
			setIsVisible(event.payload);
		});

		const unlistenMaximized = listen<boolean | { target?: string; maximized: boolean }>("dock-maximized", (event) => {
			const payload = event.payload;
			if (typeof payload === "object" && payload !== null) {
				if (payload.target && payload.target !== currentWindow.label) {
					return;
				}
				setIsMaximized(payload.maximized);
			} else {
				setIsMaximized(payload);
			}
		});

		return () => {
			unsubStoreSync();
			unlistenOverlap.then((f) => f());
			unlistenInstalledApps.then((f) => f());
			unlistenEdgeHover.then((f) => f());
			unlistenVisibility.then((f) => f());
			unlistenMaximized.then((f) => f());
		};
	}, []);

	useEffect(() => {
		if (dockExtrasPosition === "off") {
			setDockExtras([]);
			return;
		}
		let stopped = false;
		let loadSeq = 0;
		const load = async () => {
			const seq = ++loadSeq;
			try {
				const extras = await invoke<DockExtra[]>("get_dock_extras");
				// A slow load must never overwrite a newer one that already landed.
				if (!stopped && seq === loadSeq) setDockExtras(extras);
			} catch (e) {
				console.error("Failed to load dock extras:", e);
			}
		};
		load();

		// Drives can be plugged in or removed at any time; converge like the
		// window list does instead of trusting a one-shot fetch.
		const interval = setInterval(load, 10000);
		return () => {
			stopped = true;
			clearInterval(interval);
		};
	}, [
		dockExtrasPosition,
		dockExtrasDrives,
		dockExtrasRecycleBin,
		dockExtrasHiddenDrives,
		dockExtrasFolders,
		dockExtrasCustomFolders
	]);

	useEffect(() => {
		let pollSeq = 0;
		let stopped = false;

		const poll = async () => {
			if (isDragging) return;
			const seq = ++pollSeq;
			let windows: AppInfo[];
			let tray: TrayApp[];
			try {
				[windows, tray] = await Promise.all([
					invoke<AppInfo[]>("get_active_windows"),
					invoke<TrayApp[]>("get_tray_apps").catch(() => [])
				]);
			} catch (error) {
				console.error("Failed to refresh dock apps:", error);
				return;
			}
			// Ignore responses that arrive out of order: an older poll must never
			// overwrite a newer state, which would resurrect closed apps.
			if (stopped || seq !== pollSeq) return;
			setCachedTrayApps(tray);
			tray.forEach((tApp) => {
				if (tApp.path) fetchIcon(tApp.path);
			});
			const selected = selectDockTrayApps(windows, tray, observedTrayPathsRef.current, (app) =>
				pinnedApps.some((pinned) =>
					isSameApp(pinned, {
						name: app.name,
						path: app.path,
						icon: null,
						is_running: true,
						executable: fileOf(app.path)
					})
				)
			);
			observedTrayPathsRef.current = selected.observed;
			const running = mergeTrayApps(windows, selected.visible);
			setActiveApps((prev) => (sameRunningApps(prev, running) ? prev : running));

			setActiveOrder((prev) => {
				const newPaths = running.map((r) => appIdentity(r.path, r.executable, r.name));
				const existingPaths = prev.filter((p) => newPaths.includes(p));
				const addedPaths = newPaths.filter((p) => !prev.includes(p));
				const next = [...existingPaths, ...addedPaths];
				return next.length === prev.length && next.every((path, i) => path === prev[i])
					? prev
					: next;
			});

			running.forEach((app) => fetchIcon(app.path, app.name, app.hwnd));
		};

		poll();

		const unlistenWindowChange = listen("windows-changed", () => {
			poll();
		});

		// Safety net: even if a window event is missed, converge on the real state
		const interval = setInterval(poll, 10000);

		return () => {
			stopped = true;
			clearInterval(interval);
			unlistenWindowChange.then((f) => f());
		};
	}, [isDragging, pinnedApps]);

	const fetchIcon = async (path: string, name?: string, hwnd?: number, retryCount = 0) => {
		const isHost = isBrowserHost(path);
		const cacheKey =
			isHost && name ? `${path}:${name.toLowerCase()}` : hwnd ? `${path}-${hwnd}` : path;

		if (iconsRef.current[cacheKey]) return;
		try {
			const icon = await invoke<string | null>("get_app_icon", {
				path,
				name: name || null,
				hwnd: hwnd || null
			});
			if (icon) {
				iconsRef.current[cacheKey] = icon;
				if (!isHost) iconsRef.current[path] = icon;
				setIconsTick((t) => t + 1);
			} else if (retryCount < 3 && !hwnd) {
				setTimeout(() => fetchIcon(path, name, undefined, retryCount + 1), 3000 * (retryCount + 1));
			}
		} catch (e) {
			console.error(`Failed to fetch icon for ${path}:`, e);
			if (retryCount < 3 && !hwnd) {
				setTimeout(() => fetchIcon(path, name, undefined, retryCount + 1), 3000 * (retryCount + 1));
			}
		}
	};

	const handleClearIconCache = async () => {
		try {
			await invoke("clear_icon_cache");
			iconsRef.current = {};
			setIconsTick((t) => t + 1);
			pinnedApps.forEach((app) => fetchIcon(app.path));
		} catch (e) {
			console.error("Failed to clear icon cache:", e);
		}
	};

	const handleIconFileSelect = async (e: React.ChangeEvent<HTMLInputElement>) => {
		const file = e.target.files?.[0];
		const target = iconPickerTargetRef.current;
		if (!file || !target) return;

		const reader = new FileReader();
		reader.onload = async () => {
			const dataUri = reader.result as string;
			try {
				const newIcon = await invoke<string>("set_custom_icon", {
					cacheKey: target,
					iconData: dataUri
				});
				setCustomIcons((prev) => ({ ...prev, [target]: newIcon }));
			} catch (err) {
				const msg = typeof err === "string" ? err : t.dockUi.failedSetIcon;
				if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
				setToast(msg);
				toastTimerRef.current = setTimeout(() => setToast(null), 4000);
			}
		};
		reader.readAsDataURL(file);
		e.target.value = "";
	};

	const handleRemoveCustomIcon = async (app: AppInfo) => {
		try {
			await invoke("remove_custom_icon", { path: app.path, name: app.name || null });
			const isHost = isBrowserHost(app.path);
			const ck =
				isHost && app.name
					? `${app.path}:${app.name.toLowerCase()}`
					: app.hwnd
						? `${app.path}-${app.hwnd}`
						: app.path;
			setCustomIcons((prev) => {
				const next = { ...prev };
				delete next[ck];
				delete next[app.path];
				return next;
			});
			// Invalidate only this app's cached icon and re-fetch only this app
			delete iconsRef.current[ck];
			delete iconsRef.current[app.path];
			if (app.hwnd) delete iconsRef.current[`${app.path}-${app.hwnd}`];
			setIconsTick((t) => t + 1);
			fetchIcon(app.path, app.name, app.hwnd);
		} catch (err) {
			console.error("Failed to remove custom icon:", err);
		}
	};

	const handleClosePreview = async (e: React.MouseEvent, hwnd: number) => {
		e.stopPropagation();
		try {
			await invoke("close_window", { hwnd });
			setPreviewData((prev) => {
				if (!prev) return null;
				const remaining = prev.previews.filter((p) => p.hwnd !== hwnd);
				if (remaining.length === 0) {
					setHoveredApp(null);
					return null;
				}
				return { ...prev, previews: remaining };
			});
		} catch (err) {
			console.error("Failed to close window:", err);
		}
	};

	const handleAppClick = async (app: AppInfo) => {
		try {
			if (app.path === "start") {
				await invoke("open_app", { appName: "start" });
			} else if (app.is_background && app.tray_ids?.length === 1) {
				await invoke("activate_tray_icon", { trayId: app.tray_ids[0] });
			} else if (app.all_hwnds && app.all_hwnds.length > 1) {
				// Several windows: bring the most recent forward, then cycle.
				await invoke("focus_app_windows", { hwnds: app.all_hwnds.map(([hwnd]) => hwnd) });
			} else if (app.hwnd) {
				await invoke("focus_window", { hwnd: app.hwnd });
			} else {
				await invoke("open_app", { appName: app.path });
			}
		} catch (e) {
			console.error(`Failed to interact with ${app.name}:`, e);
			showActionError(e);
		}
	};

	const handleNewInstance = async (app: AppInfo) => {
		if (!app || app.path === "start") return;
		try {
			await invoke("launch_new_instance", { appPath: app.path, appName: app.name });
		} catch (e) {
			console.error(`Failed to launch a new instance of ${app.name}:`, e);
		}
	};

	// Middle-click opens a new instance, matching the native taskbar. The
	// mousedown preventDefault suppresses Chromium's autoscroll cursor.
	const handleMiddleClick = (e: React.MouseEvent, app: AppInfo) => {
		if (e.button !== 1) return;
		e.preventDefault();
		e.stopPropagation();
		handleNewInstance(app);
	};

	const togglePin = async (app: AppInfo) => {
		let newPinned;
		if (app.is_pinned) {
			newPinned = pinnedApps.filter((a) => itemKey(a) !== itemKey(app));
		} else {
			// Fuzzy guard: the same app pinned via another entry shape (running
			// window vs installed shortcut) must never create a duplicate.
			if (pinnedApps.some((a) => isSameApp(a, app))) return;
			newPinned = [...pinnedApps, { ...app, is_pinned: true, is_running: false, hwnd: undefined }];
			fetchIcon(app.path, app.name);
		}
		setPinnedApps(newPinned);
		await invoke("save_pinned_apps", { apps: newPinned });
		closeMenu();
	};

	const menuRef = useRef<HTMLDivElement>(null);
	const popupRef = useRef<HTMLDivElement>(null);

	const showActionError = (error: unknown) => {
		if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
		setToast(typeof error === "string" ? error : t.dockUi.actionError);
		toastTimerRef.current = setTimeout(() => setToast(null), 5000);
	};

	const openTrayMenu = async (trayId: string) => {
		setNativeMenuOpen(true);
		closeMenu();
		setPreviewData(null);
		try {
			// DOCK_RECT can still include the preview's padded hit area until
			// the next render. Publish the actual bar before placing its menu.
			const bar = dockRef.current?.getBoundingClientRect();
			if (bar) {
				await invoke("update_dock_rect", {
					rect: {
						x: Math.round(bar.x),
						y: Math.round(bar.y),
						width: Math.round(bar.width),
						height: Math.round(bar.height)
					}
				});
			}
			await invoke("show_tray_context_menu", { trayId });
		} catch (error) {
			showActionError(error);
		} finally {
			setNativeMenuOpen(false);
		}
	};

	const handleContextMenu = (e: React.MouseEvent, app: AppInfo | null) => {
		e.stopPropagation();
		e.preventDefault();
		setContextMenu({ x: e.clientX, y: e.clientY, app });
	};

	const handleExtraClick = (extra: DockExtra) => {
		invoke("open_dock_extra", { kind: extra.kind, path: extra.path }).catch(showActionError);
	};

	const handleExtraContextMenu = (e: React.MouseEvent, extra: DockExtra) => {
		e.stopPropagation();
		e.preventDefault();
		setContextMenu({ x: e.clientX, y: e.clientY, app: null, extra });
	};

	const ejectExtra = (extra: DockExtra) => {
		closeMenu();
		invoke("eject_dock_extra", { path: extra.path }).catch(showActionError);
	};

	const removeExtraFromDock = (extra: DockExtra) => {
		const next = removeCustomFolder(
			localStorage.getItem("zenith-dock-extras-custom-folders"),
			extra.path
		);
		localStorage.setItem("zenith-dock-extras-custom-folders", next);
		invoke("save_setting", {
			key: "zenith-dock-extras-custom-folders",
			value: next
		}).catch(console.error);
		closeMenu();
	};

	// Settings > Dock > Drives shows it again.
	const hideDriveFromDock = (extra: DockExtra) => {
		const letter = driveLetter(extra);
		if (!letter) return;
		const next = hideDrive(localStorage.getItem("zenith-dock-extras-hidden-drives"), letter);
		localStorage.setItem("zenith-dock-extras-hidden-drives", next);
		invoke("save_setting", { key: "zenith-dock-extras-hidden-drives", value: next }).catch(
			showActionError
		);
		closeMenu();
	};

	const openTaskView = () => {
		invoke("open_system_action", { action: "task-view" }).catch(showActionError);
	};

	// Like the taskbar's "Hide Task View button"; Settings turns it back on.
	const hideTaskView = () => {
		settingsStore.setLocal("zenith-dock-task-view", "false");
		localStorage.setItem("zenith-dock-task-view", "false");
		invoke("save_setting", { key: "zenith-dock-task-view", value: "false" }).catch(
			showActionError
		);
		closeMenu();
	};

	// Measured before paint: the menu's height depends on which items it shows,
	// so it opens just above the cursor and stays inside the dock window.
	// Positions are in visual pixels; the menu's CSS zoom scales left/top.
	const [menuPos, setMenuPos] = useState<{ left: number; top: number } | null>(null);
	useLayoutEffect(() => {
		if (!contextMenu || !menuRef.current) {
			setMenuPos(null);
			return;
		}
		const margin = 8;
		const r = menuRef.current.getBoundingClientRect();
		setMenuPos({
			left: Math.max(margin, Math.min(contextMenu.x, window.innerWidth - r.width - margin)),
			top: Math.max(margin, contextMenu.y - r.height - margin)
		});
	}, [contextMenu, scale]);

	const closeMenu = () => {
		setContextMenu(null);
		setActiveSubmenu(null);
		setTrayPopoverOpen(false);
		setVolumePopoverOpen(false);
		invoke("set_menu_open", { open: false, rect: null }).catch(() => {});
	};

	const closePopup = () => {
		setShowAddPopup(false);
		invoke("set_menu_open", { open: false, rect: null }).catch(() => {});
	};

	// A press outside the dock while a menu or the Add App popup is open. The
	// click itself goes to whatever is under it (the window region keeps the
	// dock out of the way), so the backend's mouse hook reports it instead.
	useEffect(() => {
		const unlisten = listen("dock-dismiss-menu", () => {
			setContextMenu(null);
			setActiveSubmenu(null);
			setShowAddPopup(false);
			setTrayPopoverOpen(false);
			setVolumePopoverOpen(false);
		});
		return () => {
			unlisten.then((f) => f());
		};
	}, []);

	// The tallest the expanded bar has been, which sets the region's bottom band.
	const dockBandHeightRef = useRef(0);
	useEffect(() => {
		dockBandHeightRef.current = 0;
	}, [dockPosition]);
	const sendDockRegion = useMemo(
		() =>
			createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			}),
		[]
	);

	// Clip the dock window to what it draws (see window_region.rs). The bar
	// gets a full-width band along the bottom, as tall as the expanded bar plus
	// room for the icons' lift and tooltips above it, so its reveal and width
	// animations are never clipped; the click-through switching still keeps
	// the band clear unless the cursor is at the dock. The floating parts are
	// measured, padded for their shadows. While an icon is dragged the whole
	// window is included so the dragged icon isn't clipped.
	useEffect(() => {
		const bar = dockRef.current?.getBoundingClientRect();
		if (bar && isExpanded && !isHidden && isVisible) {
			dockBandHeightRef.current = Math.max(
				dockBandHeightRef.current,
				isVertical ? bar.width : bar.height
			);
		}
		const band = (dockBandHeightRef.current || 72 * scale) + floatingOffset + 64 * scale;
		const wanted: RegionRect[] = [
			dockPosition === "left"
				? { x: 0, y: 0, width: band, height: window.innerHeight }
				: dockPosition === "right"
					? { x: window.innerWidth - band, y: 0, width: band, height: window.innerHeight }
					: { x: 0, y: window.innerHeight - band, width: window.innerWidth, height: band }
		];
		if (isDragging) {
			wanted.push({ x: 0, y: 0, width: window.innerWidth, height: window.innerHeight });
		}
		wanted.push(
			...measureElements([
				[".preview-tooltip", 40],
				[".context-menu", 34],
				[".submenu", 34],
				[".dock-stack-popover", 24],
				[".dock-tray-popover", 24],
				[".dock-volume-popover", 24],
				[".dock-toast", 20]
			])
		);
		// The Add App popup grows from scaleY 0, and that animation doesn't
		// re-render the dock, so its own box would be measured collapsed. Its
		// anchor isn't transformed and is exactly as tall as the open popup, so
		// the height comes from there and the width from the popup itself.
		const popup = popupRef.current;
		const anchor = popup?.parentElement;
		if (popup && anchor) {
			const p = popup.getBoundingClientRect();
			const a = anchor.getBoundingClientRect();
			wanted.push(padRect({ x: p.left, y: a.top, width: p.width, height: a.height }, 40));
		}
		sendDockRegion(wanted);
	});

	useEffect(() => {
		let open = false;
		let rect = null;

		if (contextMenu && menuRef.current) {
			const r = menuRef.current.getBoundingClientRect();
			rect = {
				x: Math.round(r.x),
				y: Math.round(r.y),
				width: Math.round(r.width + (activeSubmenu ? 160 : 0)),
				height: Math.round(r.height)
			};
			open = true;
		} else if (showAddPopup && popupRef.current) {
			const r = popupRef.current.getBoundingClientRect();
			rect = {
				x: Math.round(r.x),
				y: Math.round(r.y),
				width: Math.round(r.width),
				height: Math.round(r.height)
			};
			open = true;
		} else if (trayPopoverOpen) {
			const r = document.querySelector(".dock-tray-popover")?.getBoundingClientRect();
			if (r) {
				rect = {
					x: Math.round(r.x),
					y: Math.round(r.y),
					width: Math.round(r.width),
					height: Math.round(r.height)
				};
				open = true;
			}
		} else if (volumePopoverOpen) {
			const r = document.querySelector(".dock-volume-popover")?.getBoundingClientRect();
			if (r) {
				rect = {
					x: Math.round(r.x),
					y: Math.round(r.y),
					width: Math.round(r.width),
					height: Math.round(r.height)
				};
				open = true;
			}
		}

		invoke("set_menu_open", { open, rect }).catch(() => {});
	}, [contextMenu, menuPos, showAddPopup, trayPopoverOpen, volumePopoverOpen, pinnedApps, activeApps, activeSubmenu, scale]);

	const dockItems = useMemo(() => {
		const runningMap = new Map();
		activeApps.forEach((a) => {
			const id = appIdentity(a.path, a.executable, a.name);
			if (!runningMap.has(id)) runningMap.set(id, a);
		});

		const matchedRunningKeys = new Set<string>();

		const findRunningApp = (p: AppInfo) => {
			// 1. Try exact match by identity
			const id = appIdentity(p.path, p.executable, p.name);
			let running = runningMap.get(id);
			if (running) {
				matchedRunningKeys.add(appIdentity(running.path, running.executable, running.name));
				return running;
			}

			// 2. Try match by path (without executable)
			const pathId = appIdentity(p.path);
			running = runningMap.get(pathId);
			if (running) {
				matchedRunningKeys.add(appIdentity(running.path, running.executable, running.name));
				return running;
			}

			// 3. Try fallback match by executable name if defined
			if (p.executable) {
				const targetExe = p.executable.toLowerCase();
				const found = activeApps.find(
					(a) => !isIdentifier(a.path) && a.executable?.toLowerCase() === targetExe
				);
				if (found) {
					matchedRunningKeys.add(appIdentity(found.path, found.executable, found.name));
					return found;
				}
			}

			// 4. Try fallback match by path's file name (e.g., if path is "msedge" and running app's executable is "msedge.exe")
			const pinFilename = p.path.split("/").pop()?.split("\\").pop()?.toLowerCase() || "";
			if (pinFilename) {
				const found = activeApps.find((a) => {
					if (isIdentifier(a.path)) return false;
					const runExe =
						a.executable?.toLowerCase() ||
						a.path.split("/").pop()?.split("\\").pop()?.toLowerCase() ||
						"";
					return (
						runExe === pinFilename ||
						runExe === `${pinFilename}.exe` ||
						`${runExe}.exe` === pinFilename
					);
				});
				if (found) {
					matchedRunningKeys.add(appIdentity(found.path, found.executable, found.name));
					return found;
				}
			}

			// A pinned shell id and a visible window can have different paths
			// (for example io.github.abdulllrahmandev.zenith and zenith.exe). Match both visible
			// and background apps so the window cannot become a second dock item.
			const equivalent = activeApps.find(
				(app) => !matchedRunningKeys.has(itemKey(app)) && isSameApp(p, app)
			);
			if (equivalent) {
				matchedRunningKeys.add(itemKey(equivalent));
				return equivalent;
			}
			return undefined;
		};

		const isAppOnCurrentMonitor = (app?: AppInfo | null) => {
			if (!dockIsolation || !currentMonitorId || !app) return true;
			if (!app.monitor_id && (!app.all_monitors || app.all_monitors.length === 0)) return true;
			if (app.monitor_id === currentMonitorId) return true;
			if (app.all_monitors && app.all_monitors.includes(currentMonitorId)) return true;
			return false;
		};

		const pinned: AppInfo[] = [
			{
				name: t.dockUi.start,
				path: "start",
				icon: null,
				is_running: false,
				is_pinned: true,
				hwnd: undefined,
				all_hwnds: undefined,
				executable: undefined
			},
			...pinnedApps.map((p) => {
				const running = findRunningApp(p);
				const isRunningOnThisMonitor = !!running && isAppOnCurrentMonitor(running);
				return {
					...p,
					is_running: isRunningOnThisMonitor,
					hwnd: isRunningOnThisMonitor ? running?.hwnd : undefined,
					all_hwnds: isRunningOnThisMonitor ? running?.all_hwnds : undefined,
					tray_ids: isRunningOnThisMonitor ? running?.tray_ids : undefined,
					is_background: isRunningOnThisMonitor ? running?.is_background : undefined
				};
			})
		];

		const unpinned = activeOrder
			.map((id) => activeApps.find((a) => appIdentity(a.path, a.executable, a.name) === id))
			.filter(
				(a): a is AppInfo =>
					!!a &&
					!matchedRunningKeys.has(appIdentity(a.path, a.executable, a.name)) &&
					isAppOnCurrentMonitor(a)
			);

		return [...pinned, ...unpinned];
	}, [pinnedApps, activeApps, activeOrder, dockIsolation, currentMonitorId, t]);

	const startItem = useMemo(
		() => dockItems.find((i) => i.path === "start") as AppInfo,
		[dockItems]
	);
	const pinnedItems = useMemo(
		() => dockItems.filter((i) => i.path !== "start" && i.is_pinned),
		[dockItems]
	);
	const unpinnedItems = useMemo(() => dockItems.filter((i) => !i.is_pinned), [dockItems]);

	// Latest state for the Win+Number listener, which subscribes only once.
	useEffect(() => {
		pinnedItemsRef.current = pinnedItems;
		handleAppClickRef.current = handleAppClick;
	});

	useEffect(() => {
		// The backend claims Win+1-9 while the native taskbar is hidden and reports
		// which pinned slot was pressed; behaviour matches a click on that icon.
		const unlisten = listen<number>("dock-win-number", (event) => {
			const app = pinnedItemsRef.current[event.payload];
			if (app) handleAppClickRef.current(app);
		});
		return () => {
			unlisten.then((f) => f());
		};
	}, []);

	// Items are keyed by identity, not path: web apps running in the same
	// browser share one executable path.
	const handleReorder = (newKeys: string[]) => {
		const oldKeys = pinnedApps.map(itemKey);
		if (JSON.stringify(newKeys) !== JSON.stringify(oldKeys)) {
			const reordered = newKeys
				.map((key) => pinnedApps.find((p) => itemKey(p) === key))
				.filter((p): p is AppInfo => !!p);
			setPinnedApps(reordered);
		}
	};

	const handleDragEnd = () => {
		setIsDragging(false);
		setPressedApp(null);
		invoke("save_pinned_apps", { apps: pinnedApps }).catch(console.error);
	};

	useEffect(() => {
		// Only report true dock-window hover, not the edge-hover from Rust,
		// to avoid a feedback loop that keeps the dock open.
		invoke("set_dock_hovered", { hovered: isDockHovered }).catch(() => {});
	}, [isDockHovered]);

	useEffect(() => {
		const handleBlur = () => {
			setIsDragging(false);
			setHoveredApp(null);
			setPressedApp(null);
			closeMenu();
			closePopup();
		};
		const handlePointerUp = () => {
			setIsDragging(false);
		};
		window.addEventListener("blur", handleBlur);
		window.addEventListener("pointerup", handlePointerUp);
		return () => {
			window.removeEventListener("blur", handleBlur);
			window.removeEventListener("pointerup", handlePointerUp);
		};
	}, []);

	useEffect(() => {
		if (previewTimerRef.current) clearTimeout(previewTimerRef.current);
		isPreviewHoveredRef.current = false;
		hoveredAppRef.current = hoveredApp;

		if (!hoveredApp) {
			const timer = setTimeout(() => setPreviewData(null), 100);
			return () => clearTimeout(timer);
		}

		if (hoveredApp && !isDragging) {
			const app = dockItems.find((a) => itemKey(a) === hoveredApp);
			if (app && app.is_running && !app.is_background) {
				const hwndsToCapture = app.all_hwnds || (app.hwnd ? [[app.hwnd, app.name]] : []);

				previewTimerRef.current = setTimeout(async () => {
					try {
						const results = await Promise.all(
							hwndsToCapture.map(async ([hwnd, title]) => {
								try {
									const res = await invoke<[string, number] | null>("capture_window_thumbnail", {
										hwnd,
										maxWidth: 320,
										maxHeight: 200
									});
									if (res) {
										const [image, lastFocused] = res;
										return { hwnd, title, image, lastFocused };
									}
								} catch {}
								return null;
							})
						);

						const captured = results
							.filter(
								(r): r is { hwnd: number; title: string; image: string; lastFocused: number } =>
									r !== null
							)
							.sort((a, b) => b.lastFocused - a.lastFocused)
							.map(({ hwnd, title, image }) => ({ hwnd, title, image }));

						const currentHovered = hoveredAppRef.current;
						if (captured.length > 0 && currentHovered === itemKey(app)) {
							setPreviewData({ id: itemKey(app), previews: captured });
						} else if (currentHovered === itemKey(app)) {
							setPreviewData(null);
						}
					} catch (e) {
						console.error("Failed to capture thumbnails:", e);
						setPreviewData(null);
					}
				}, 300);
			} else {
				setPreviewData(null);
			}
		}

		return () => {
			if (previewTimerRef.current) clearTimeout(previewTimerRef.current);
		};
	}, [hoveredApp, isDragging, dockItems]);

	useEffect(() => {
		if (!dockDragDropOpen) {
			setDropTargetKey(null);
			return;
		}
		let cancelled = false;
		let unlisten: (() => void) | undefined;
		currentWindow
			.onDragDropEvent(async (event) => {
				if (cancelled) return;
				const payload = event.payload;
				if (payload.type === "leave") {
					setDropTargetKey(null);
					return;
				}
				const x = payload.position.x / scale;
				const y = payload.position.y / scale;
				const el = document.elementFromPoint(x, y) as HTMLElement | null;
				const recycleEl = el?.closest("[data-drop-recycle-bin]") as HTMLElement | null;
				const appEl = el?.closest("[data-drop-app-path]") as HTMLElement | null;
				const targetKey = recycleEl
					? "__recycle_bin__"
					: appEl?.getAttribute("data-drop-app-path") ?? null;

				if (payload.type === "over" || payload.type === "enter") {
					setDropTargetKey(targetKey);
					return;
				}
				if (payload.type === "drop") {
					setDropTargetKey(null);
					const paths = payload.paths ?? [];
					if (paths.length === 0) return;
					if (recycleEl) {
						try {
							const moved = await invoke<number>("move_paths_to_recycle_bin", {
								filePaths: paths
							});
							if (moved > 0) showActionError(t.dockUi.movedToRecycleBin(moved));
						} catch {
							showActionError(t.dockUi.actionError);
						}
					} else if (appEl) {
						const appPath = appEl.getAttribute("data-drop-app-path");
						const appName = appEl.getAttribute("data-drop-app-name") || "";
						if (!appPath) return;
						try {
							await invoke("open_files_with_app", { appPath, filePaths: paths });
							if (appName) showActionError(t.dockUi.openedWithApp(appName));
						} catch {
							showActionError(t.dockUi.actionError);
						}
					}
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
	}, [dockDragDropOpen, scale, t]);

	const iconVariants = {
		idle: { y: 0, scale: 1 },
		hover: { y: -5, scale: 1.1 },
		drag: { y: -10, scale: 1.1, opacity: 0.8 },
		tap: { scale: 0.95 }
	};

	const renderExtra = (extra: DockExtra) => (
		<motion.div
			key={extra.id}
			layout
			initial={{ opacity: 0, scale: 0 }}
			animate={{ opacity: 1, scale: 1 }}
			exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
			className={`dock-icon-wrapper${extra.kind === "recycle-bin" && dropTargetKey === "__recycle_bin__" ? " is-drop-target" : ""}`}
			data-drop-recycle-bin={extra.kind === "recycle-bin" ? "true" : undefined}
			onContextMenu={(e) => handleExtraContextMenu(e, extra)}
			onMouseEnter={() => setHoveredApp(extra.id)}
			onMouseLeave={() => {
				setHoveredApp(null);
				setPressedApp(null);
			}}
			onMouseDown={(e) => {
				if (e.button === 1) e.preventDefault();
			}}
			onClick={(e) => {
				e.stopPropagation();
				handleExtraClick(extra);
			}}
		>
			{hoveredApp === extra.id && <div className="tooltip">{extra.name}</div>}
			<motion.div
				className="dock-icon"
				variants={iconVariants}
				animate={pressedApp === extra.id ? "tap" : hoveredApp === extra.id ? "hover" : "idle"}
				onPointerDown={() => setPressedApp(extra.id)}
				onPointerUp={() => setPressedApp(null)}
				onPointerCancel={() => setPressedApp(null)}
			>
				{extra.icon ? (
					<img src={extra.icon} alt={extra.name} draggable={false} />
				) : (
					<div className="fallback-icon">{extra.name[0]}</div>
				)}
			</motion.div>
		</motion.div>
	);

	return (
		<div
			className={`dock-container dock-pos-${dockPosition} ${isVertical ? "dock-vertical" : ""} ${isDragging ? "dragging" : ""}`}
			onClick={closeMenu}
			style={
				{
					"--dock-icon-size": `${dockIconSize}px`,
					"--dock-img-size": `${Math.round(dockIconSize * (28 / 36))}px`,
					"--dock-icon-only-img-size": `${Math.round(dockIconSize * (32 / 36))}px`,
					"--dock-svg-size": `${Math.round(dockIconSize * (24 / 36))}px`,
					"--dock-base-height": `${dockBaseHeight}px`,
					"--dock-bottom-offset": `${floatingOffset}px`
				} as CSSProperties
			}
		>
			{showDockWings && (
				<DockFixedWings
					showTray={dockWingTray}
					showMedia={dockWingMedia}
					fullWidth={isAdaptive}
					scale={scale}
					lang={dir === "rtl" ? "ar" : "en"}
					trayOpen={trayPopoverOpen}
					volumeOpen={volumePopoverOpen}
					initialTrayApps={cachedTrayApps}
					sharedIcons={iconsRef.current}
					onToggleTray={() => {
						setVolumePopoverOpen(false);
						setTrayPopoverOpen((prev) => !prev);
					}}
					onCloseTray={() => setTrayPopoverOpen(false)}
					onToggleVolume={() => {
						setTrayPopoverOpen(false);
						setVolumePopoverOpen((prev) => !prev);
					}}
					onCloseVolume={() => setVolumePopoverOpen(false)}
					labels={{
						sound: t.dock.wingSound,
						mute: t.dock.wingMute,
						notifications: t.dock.wingNotifications,
						tray: t.dock.wingTrayBtn,
						trayLoading: t.dock.wingTrayLoading,
						trayEmpty: t.dock.wingTrayEmpty,
						trayOpenWindows: t.dock.wingTrayOpenWindows,
						trayTitle: t.dock.wingTrayTitle,
						trayOpen: t.dock.wingTrayOpen,
						trayMenu: t.dock.wingTrayMenu,
						trayQuit: t.dock.wingTrayQuit,
						playPause: t.dock.wingPlayPause,
						next: t.dock.wingNext
					}}
					onMouseEnter={() => setIsDockHovered(true)}
					onMouseLeave={() => setIsDockHovered(false)}
				/>
			)}
			<div
				style={{
					width: "100%",
					height: "100%",
					display: "flex",
					justifyContent:
						dockPosition === "left"
							? "flex-start"
							: dockPosition === "right"
								? "flex-end"
								: "center",
					alignItems: isVertical ? "center" : "flex-end"
				}}
			>
				<motion.div
					ref={dockRef}
					layout
					className={`dock ${isExpanded && !isHidden ? "dock-expanded" : ""} ${isImpacted && !isExpanded && !isHidden ? "dock-impacted" : ""} ${dockIconOnly ? "dock-icon-only" : ""} ${isAdaptive ? "dock-adaptive" : ""} ${isFloating ? "dock-floating" : ""}`}
					onMouseEnter={() => setIsDockHovered(true)}
					onMouseLeave={() => {
						setIsDockHovered(false);
						setHoveredApp(null);
						setPressedApp(null);
					}}
					initial={{
						x: dockPosition === "left" ? -150 : dockPosition === "right" ? 150 : 0,
						y: isVertical ? 0 : -800,
						opacity: 1,
						width: 34,
						height: 34,
						borderTopLeftRadius: 17,
						borderTopRightRadius: 17,
						borderBottomLeftRadius: 17,
						borderBottomRightRadius: 17
					}}
					animate={{
						x: !isReady
							? dockPosition === "left"
								? -150
								: dockPosition === "right"
									? 150
									: 0
							: dockPosition === "left"
								? isVisible
									? isHidden
										? -Math.max(100, Math.round(dockBaseHeight * scale) + 40)
										: floatingOffset
									: -150
								: dockPosition === "right"
									? isVisible
										? isHidden
											? Math.max(100, Math.round(dockBaseHeight * scale) + 40)
											: -floatingOffset
										: 150
									: 0,
						y: isVertical
							? 0
							: !isReady
								? -800
								: isVisible
									? isHidden
										? Math.max(100, Math.round(dockBaseHeight * scale) + 40)
										: -floatingOffset
									: 150,
						width:
							isExpanded && !isHidden && isVisible
								? isVertical
									? "auto"
									: isAdaptive
										? adaptiveWidth
										: "auto"
								: 34,
						height: isExpanded && !isHidden && isVisible ? "auto" : 34,
						borderTopLeftRadius: isAdaptive
							? 0
							: isFloating
								? (isImpacted || isExpanded) && !isHidden && isVisible
									? 18
									: 17
								: dockPosition === "left"
									? 0
									: (isImpacted || isExpanded) && !isHidden && isVisible
										? 18
										: 17,
						borderTopRightRadius: isAdaptive
							? 0
							: isFloating
								? (isImpacted || isExpanded) && !isHidden && isVisible
									? 18
									: 17
								: dockPosition === "right"
									? 0
									: (isImpacted || isExpanded) && !isHidden && isVisible
										? 18
										: 17,
						borderBottomLeftRadius: isAdaptive
							? 0
							: isFloating
								? (isImpacted || isExpanded) && !isHidden && isVisible
									? 18
									: 17
								: dockPosition === "left" || dockPosition === "bottom"
									? (isImpacted || isExpanded) && !isHidden && isVisible
										? 0
										: 17
									: (isImpacted || isExpanded) && !isHidden && isVisible
										? 18
										: 17,
						borderBottomRightRadius: isAdaptive
							? 0
							: isFloating
								? (isImpacted || isExpanded) && !isHidden && isVisible
									? 18
									: 17
								: dockPosition === "right" || dockPosition === "bottom"
									? (isImpacted || isExpanded) && !isHidden && isVisible
										? 0
										: 17
									: (isImpacted || isExpanded) && !isHidden && isVisible
										? 18
										: 17,
						opacity: isVisible ? 1 : 0,
						scale: scale
					}}
					transition={{
						y: { type: "spring", stiffness: 400, damping: 35, mass: 0.8 },
						width: { type: "spring", stiffness: 250, damping: 22, mass: 0.8 },
						height: { type: "spring", stiffness: 250, damping: 22, mass: 0.8 },
						layout: isDragging ? { duration: 0 } : { type: "spring", stiffness: 300, damping: 25 },
						borderTopLeftRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderTopRightRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderBottomLeftRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderBottomRightRadius: { type: "spring", stiffness: 500, damping: 30 },
						opacity: { type: "tween", duration: 0.2 },
						scale: { duration: 0 }
					}}
					style={{
						originX: dockPosition === "left" ? 0 : dockPosition === "right" ? 1 : 0.5,
						originY: isVertical ? 0.5 : 1,
						minWidth: 34
					}}
					onContextMenu={(e) => handleContextMenu(e, null)}
				>
					<EdgeSurface edge={dockPosition} flares={!isAdaptive && !isFloating && isExpanded && !isHidden} />
					<AnimatePresence>
						{isExpanded && (
							<motion.div
								key="dock-content"
								initial={{ opacity: 0 }}
								animate={{ opacity: 1 }}
								exit={{ opacity: 0 }}
								transition={{ duration: 0.15 }}
								className="dock-reorder-container"
							>
								{startItem && (
									<motion.div
										initial={{ opacity: 0, scale: 0 }}
										animate={{ opacity: 1, scale: 1 }}
										transition={{
											opacity: { duration: 0.15, delay: 0.15 },
											scale: { type: "spring", stiffness: 400, damping: 25, delay: 0.15 }
										}}
										className="dock-icon-wrapper"
										onContextMenu={(e) => handleContextMenu(e, startItem)}
										onMouseEnter={() => setHoveredApp(itemKey(startItem))}
										onMouseLeave={() => {
											setHoveredApp(null);
											setPressedApp(null);
										}}
									>
										{(!dockPreviewEnabled ||
											(dockPreviewEnabled && hoveredApp === itemKey(startItem))) && (
											<div className="tooltip">{startItem.name}</div>
										)}
										<motion.div
											className="dock-icon"
											variants={iconVariants}
											animate={
												pressedApp === itemKey(startItem)
													? "tap"
													: hoveredApp === itemKey(startItem)
														? "hover"
														: "idle"
											}
											onPointerDown={() => setPressedApp(itemKey(startItem))}
											onPointerUp={() => setPressedApp(null)}
											onPointerCancel={() => setPressedApp(null)}
											onClick={(e) => {
												e.stopPropagation();
												handleAppClick(startItem);
											}}
										>
											<img
												src={resolveStartIcon(startIcon)}
												alt={t.dockUi.start}
												className="zenith-icon-img"
												style={
													startIcon.startsWith("custom:") ? { borderRadius: "8px" } : undefined
												}
												draggable={false}
											/>
										</motion.div>
									</motion.div>
								)}

								{dockTaskView && (
									<motion.div
										key="task-view"
										initial={{ opacity: 0, scale: 0 }}
										animate={{ opacity: 1, scale: 1 }}
										exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
										className="dock-icon-wrapper"
										onContextMenu={(e) => {
											e.stopPropagation();
											e.preventDefault();
											setContextMenu({ x: e.clientX, y: e.clientY, app: null, taskView: true });
										}}
										onMouseEnter={() => setHoveredApp("task-view")}
										onMouseLeave={() => {
											setHoveredApp(null);
											setPressedApp(null);
										}}
									>
										{(!dockPreviewEnabled || hoveredApp === "task-view") && (
											<div className="tooltip">{t.dockUi.taskView}</div>
										)}
										<motion.div
											className="dock-icon"
											variants={iconVariants}
											animate={
												pressedApp === "task-view"
													? "tap"
													: hoveredApp === "task-view"
														? "hover"
														: "idle"
											}
											onPointerDown={() => setPressedApp("task-view")}
											onPointerUp={() => setPressedApp(null)}
											onPointerCancel={() => setPressedApp(null)}
											onClick={(e) => {
												e.stopPropagation();
												openTaskView();
											}}
										>
											<TaskViewIcon />
										</motion.div>
									</motion.div>
								)}

								{dockExtrasPosition === "left" && dockExtras.length > 0 && (
									<>
										{dockExtras.map((extra) => renderExtra(extra))}
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
									</>
								)}

								<Reorder.Group
									as="div"
									axis={isVertical ? "y" : "x"}
									values={pinnedItems.map(itemKey)}
									onReorder={handleReorder}
									className="dock-reorder-group"
								>
									{pinnedItems
										.filter(
											(app) =>
												!dockStacksEnabled ||
												!dockStacks.some((s) => s.appKeys.includes(itemKey(app)))
										)
										.map((app) => (
										<Reorder.Item
											as="div"
											key={itemKey(app)}
											value={itemKey(app)}
											style={{ position: "relative" }}
											onDragStart={() => {
												setIsDragging(true);
												setHoveredApp(null);
												setPressedApp(null);
											}}
											onDragEnd={handleDragEnd}
											onContextMenu={(e) => handleContextMenu(e, app)}
											onMouseDown={(e) => {
												if (e.button === 1) e.preventDefault();
											}}
											onAuxClick={(e) => handleMiddleClick(e, app)}
											onClick={(e) => {
												e.stopPropagation();
												if (!isDragging) handleAppClick(app);
											}}
										>
											<motion.div
												className={`dock-icon-wrapper${dropTargetKey === app.path ? " is-drop-target" : ""}`}
												data-drop-app-path={app.path}
												data-drop-app-name={app.name}
												initial={ITEM_INITIAL}
												animate={ITEM_ANIMATE}
												exit={ITEM_EXIT}
												transition={ITEM_ENTRY_TRANSITION}
												onMouseEnter={() => {
													isPreviewHoveredRef.current = false;
													setHoveredApp(itemKey(app));
												}}
												onPointerMove={() => {
													const key = itemKey(app);
													if (hoveredAppRef.current !== key) {
														isPreviewHoveredRef.current = false;
														setHoveredApp(key);
													}
												}}
												onPointerUp={() => setPressedApp(null)}
												onMouseLeave={() => {
													if (!isPreviewHoveredRef.current) {
														setHoveredApp(null);
														setPressedApp(null);
													}
												}}
											>
												<AnimatePresence>
													{dockPreviewEnabled &&
														previewData &&
														previewData.id === itemKey(app) &&
														hoveredApp === itemKey(app) && (
															<motion.div
																className={`preview-tooltip ${previewData.previews.length > 1 ? "multi" : ""}`}
																initial={{ opacity: 0, y: 10, scale: 0.95 }}
																animate={{ opacity: 1, y: 0, scale: 1 }}
																exit={{ opacity: 0, scale: 0.95 }}
																transition={{ duration: 0.15 }}
																onMouseEnter={() => {
																	isPreviewHoveredRef.current = true;
																}}
																onMouseLeave={() => {
																	isPreviewHoveredRef.current = false;
																	setHoveredApp(null);
																	setPressedApp(null);
																}}
															>
																<div className="preview-items">
																	{previewData.previews.map((prev, idx) => (
																		<div
																			key={prev.hwnd}
																			className="preview-item"
																			onClick={() => invoke("focus_window", { hwnd: prev.hwnd })}
																		>
																			<img src={prev.image} alt={`Preview ${idx}`} />
																			<div className="preview-label">{prev.title || app.name}</div>
																			{dockWindowActions && (
																				<>
																					<button
																						className="preview-action-btn preview-pin-btn"
																						onClick={(e) => {
																							e.stopPropagation();
																							invoke("toggle_window_topmost", { hwnd: prev.hwnd }).catch(
																								showActionError
																							);
																						}}
																						title={t.dockUi.pinWindow}
																					>
																						📌
																					</button>
																					<button
																						className="preview-action-btn preview-move-btn"
																						onClick={(e) => {
																							e.stopPropagation();
																							invoke("move_window_to_next_display", { hwnd: prev.hwnd }).catch(
																								showActionError
																							);
																						}}
																						title={t.dockUi.moveToNextDisplay}
																					>
																						⇄
																					</button>
																				</>
																			)}
																			<button
																				className="preview-close-btn"
																				onClick={(e) => handleClosePreview(e, prev.hwnd)}
																				title={t.dockUi.closeWindow}
																			>
																				<svg
																					width="10"
																					height="10"
																					viewBox="0 0 24 24"
																					fill="none"
																					stroke="currentColor"
																					strokeWidth="3"
																					strokeLinecap="round"
																				>
																					<line x1="18" y1="6" x2="6" y2="18"></line>
																					<line x1="6" y1="6" x2="18" y2="18"></line>
																				</svg>
																			</button>
																		</div>
																	))}
																</div>
															</motion.div>
														)}
												</AnimatePresence>

												{/* Fallback to text tooltip if previews are disabled, app isn't running, or preview failed to load */}
												{(!dockPreviewEnabled ||
													(dockPreviewEnabled && hoveredApp === itemKey(app) && !previewData)) && (
													<div className="tooltip">{app.name}</div>
												)}
												<motion.div
													className="dock-icon"
													variants={iconVariants}
													animate={
														pressedApp === itemKey(app)
															? "tap"
															: isDragging && !app.is_pinned
																? "idle"
																: hoveredApp === itemKey(app) && !isDragging
																	? "hover"
																	: "idle"
													}
													whileDrag="drag"
													onPointerDown={() => setPressedApp(itemKey(app))}
													onPointerUp={() => setPressedApp(null)}
													onPointerCancel={() => setPressedApp(null)}
												>
													{(() => {
														const isHost = isBrowserHost(app.path);
														const cacheKey = isHost
															? `${app.path}:${app.name.toLowerCase()}`
															: app.hwnd
																? `${app.path}-${app.hwnd}`
																: app.path;
														// Running host items must not use the shared path fallback: the
														// browser and its PWAs share one path, so it would leak one item's
														// icon onto the others.
														const allowPathFallback = !isHost || !app.is_running;
														const isZenithOrSettings =
															app.name.toLowerCase() === "settings" ||
																	app.name.toLowerCase() === "zenith" ||
																	app.path.toLowerCase().includes("zenith.exe");

														const icon = isZenithOrSettings
															? (customIcons[cacheKey] || resolveStartIcon(startIcon))
															: (customIcons[cacheKey] ||
																(allowPathFallback && customIcons[app.path]) ||
																iconsRef.current[cacheKey] ||
																(allowPathFallback && iconsRef.current[app.path]) ||
																app.icon);

														return icon ? (
															<img
																src={icon}
																alt={app.name}
																className={isZenithOrSettings ? "zenith-icon-img" : ""}
																draggable={false}
															/>
														) : (
															<div className="fallback-icon">{app.name[0]}</div>
														);
													})()}
												</motion.div>
												{app.is_running && (
													<WindowDots
														count={app.all_hwnds?.length ?? 1}
														background={app.is_background}
													/>
												)}
											</motion.div>
											{dockStacksEnabled && dockSpacers.includes(itemKey(app)) && (
												<div className="dock-custom-spacer" role="separator" aria-orientation="vertical" />
											)}
										</Reorder.Item>
									))}
								</Reorder.Group>
								{dockStacksEnabled &&
									dockStacks.map((stack) => {
										const stackApps = stack.appKeys
											.map((k) => pinnedItems.find((p) => itemKey(p) === k))
											.filter((p): p is AppInfo => !!p);
										if (stackApps.length === 0) return null;
										const isStackOpen = openStackId === stack.id;
										return (
											<div key={stack.id} className="dock-icon-wrapper dock-stack-wrapper">
												<button
													type="button"
													className={`dock-stack-tile${isStackOpen ? " is-open" : ""}`}
													title={stack.name}
													onClick={(e) => {
														e.stopPropagation();
														setOpenStackId(isStackOpen ? null : stack.id);
													}}
												>
													{stackApps.slice(0, 4).map((sa) => (
														<img
															key={itemKey(sa)}
															src={iconsRef.current[sa.path] || ""}
															alt={sa.name}
															draggable={false}
														/>
													))}
												</button>
												{isStackOpen && (
													<div className="dock-stack-popover" onClick={(e) => e.stopPropagation()}>
														<div className="dock-stack-popover-header">
															<span>{stack.name}</span>
															<button
																type="button"
																className="dock-stack-delete-btn"
																title={t.dockUi.deleteStack}
																onClick={() => {
																	const next = serializeDockStacks(
																		deleteDockStack(dockStacks, stack.id)
																	);
																	invoke("save_setting", {
																		key: "zenith-dock-stacks",
																		value: next
																	}).catch(showActionError);
																	setOpenStackId(null);
																}}
															>
																×
															</button>
														</div>
														<div className="dock-stack-grid">
															{stackApps.map((sa) => (
																<div key={itemKey(sa)} className="dock-stack-item">
																	<button
																		type="button"
																		className="dock-stack-item-btn"
																		onClick={() => {
																			handleAppClick(sa);
																			setOpenStackId(null);
																		}}
																		title={sa.name}
																	>
																		<img src={iconsRef.current[sa.path] || ""} alt={sa.name} draggable={false} />
																		<span>{sa.name}</span>
																	</button>
																	<button
																		type="button"
																		className="dock-stack-item-remove"
																		title={t.dockUi.removeFromStack}
																		onClick={() => {
																			const next = serializeDockStacks(
																				removeAppFromStack(dockStacks, itemKey(sa))
																			);
																			invoke("save_setting", {
																				key: "zenith-dock-stacks",
																				value: next
																			}).catch(showActionError);
																		}}
																	>
																		×
																	</button>
																</div>
															))}
														</div>
													</div>
												)}
											</div>
										);
									})}

								{dockSeparatorEnabled &&
									unpinnedItems.length > 0 &&
									(pinnedItems.length > 0 || startItem) && (
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
									)}

								{unpinnedItems.map((app) => (
									<motion.div
										key={itemKey(app)}
										layout
										initial={{ opacity: 0, scale: 0 }}
										animate={{
											opacity: 1,
											scale: 1,
											transition: {
												opacity: { duration: 0.15, delay: 0.15 },
												scale: { type: "spring", stiffness: 400, damping: 25, delay: 0.15 }
											}
										}}
										exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
										className="dock-icon-wrapper"
										onContextMenu={(e) => handleContextMenu(e, app)}
										onMouseEnter={() => setHoveredApp(itemKey(app))}
										onMouseLeave={() => {
											if (!isPreviewHoveredRef.current) {
												setHoveredApp(null);
												setPressedApp(null);
											}
										}}
										onMouseDown={(e) => {
											if (e.button === 1) e.preventDefault();
										}}
										onAuxClick={(e) => handleMiddleClick(e, app)}
										onClick={(e) => {
											e.stopPropagation();
											handleAppClick(app);
										}}
									>
										<AnimatePresence>
											{dockPreviewEnabled &&
												previewData &&
												previewData.id === itemKey(app) &&
												hoveredApp === itemKey(app) && (
													<motion.div
														className={`preview-tooltip ${previewData.previews.length > 1 ? "multi" : ""}`}
														initial={{ opacity: 0, y: 10, scale: 0.95 }}
														animate={{ opacity: 1, y: 0, scale: 1 }}
														exit={{ opacity: 0, scale: 0.95 }}
														transition={{ duration: 0.15 }}
														onMouseEnter={() => {
															isPreviewHoveredRef.current = true;
														}}
														onMouseLeave={() => {
															isPreviewHoveredRef.current = false;
															setHoveredApp(null);
															setPressedApp(null);
														}}
													>
														<div className="preview-items">
															{previewData.previews.map((prev, idx) => (
																<div
																	key={prev.hwnd}
																	className="preview-item"
																	onClick={() => invoke("focus_window", { hwnd: prev.hwnd })}
																>
																	<img src={prev.image} alt={`Preview ${idx}`} />
																	<div className="preview-label">{prev.title || app.name}</div>
																	<button
																		className="preview-close-btn"
																		onClick={(e) => handleClosePreview(e, prev.hwnd)}
																		title={t.dockUi.closeWindow}
																	>
																		<svg
																			width="10"
																			height="10"
																			viewBox="0 0 24 24"
																			fill="none"
																			stroke="currentColor"
																			strokeWidth="3"
																			strokeLinecap="round"
																		>
																			<line x1="18" y1="6" x2="6" y2="18"></line>
																			<line x1="6" y1="6" x2="18" y2="18"></line>
																		</svg>
																	</button>
																</div>
															))}
														</div>
													</motion.div>
												)}
										</AnimatePresence>
										{(!dockPreviewEnabled ||
											(dockPreviewEnabled && hoveredApp === itemKey(app) && !previewData)) && (
											<div className="tooltip">{app.name}</div>
										)}
										<motion.div
											className="dock-icon"
											variants={iconVariants}
											animate={
												pressedApp === itemKey(app)
													? "tap"
													: hoveredApp === itemKey(app) && !isDragging
														? "hover"
														: "idle"
											}
											onPointerDown={() => setPressedApp(itemKey(app))}
											onPointerUp={() => setPressedApp(null)}
											onPointerCancel={() => setPressedApp(null)}
										>
											{(() => {
												const isHost = isBrowserHost(app.path);
												const cacheKey = isHost
													? `${app.path}:${app.name.toLowerCase()}`
													: app.hwnd
														? `${app.path}-${app.hwnd}`
														: app.path;
												// Running host items must not use the shared path fallback: the
												// browser and its PWAs share one path, so it would leak one item's
												// icon onto the others.
												const allowPathFallback = !isHost || !app.is_running;
												const isZenithOrSettings =
													app.name.toLowerCase() === "settings" ||
													app.name.toLowerCase() === "zenith" ||
													app.path.toLowerCase().includes("zenith.exe");

												const icon = isZenithOrSettings
													? (customIcons[cacheKey] || resolveStartIcon(startIcon))
													: (customIcons[cacheKey] ||
														(allowPathFallback && customIcons[app.path]) ||
														iconsRef.current[cacheKey] ||
														(allowPathFallback && iconsRef.current[app.path]) ||
														app.icon);

												return icon ? (
													<img
														src={icon}
														alt={app.name}
														className={isZenithOrSettings ? "zenith-icon-img" : ""}
														draggable={false}
													/>
												) : (
													<div className="fallback-icon">{app.name[0]}</div>
												);
											})()}
										</motion.div>
										{app.is_running && (
											<WindowDots
												count={app.all_hwnds?.length ?? 1}
												background={app.is_background}
											/>
										)}
									</motion.div>
								))}

								{dockExtrasPosition === "right" && dockExtras.length > 0 && (
									<>
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
										{dockExtras.map((extra) => renderExtra(extra))}
									</>
								)}
							</motion.div>
						)}
					</AnimatePresence>
				</motion.div>
			</div>

			{contextMenu && (
				<div
					ref={menuRef}
					className="context-menu"
					dir={dir}
					style={{
						left: (menuPos?.left ?? contextMenu.x) / scale,
						top: (menuPos?.top ?? contextMenu.y) / scale,
						visibility: menuPos ? "visible" : "hidden",
						zoom: scale
					}}
					onClick={(e) => e.stopPropagation()}
				>
					{!contextMenu.extra &&
						!contextMenu.taskView &&
						(!contextMenu.app || contextMenu.app.path === "start") && (
						<div
							style={{
								maxHeight: Math.max(64, window.innerHeight / scale - 200),
								overflowY: "auto"
							}}
						>
							{(contextMenu.app
								? [
										["installed-apps", t.dockUi.startMenu.installedApps],
										["power-options", t.dockUi.startMenu.powerOptions],
										["device-manager", t.dockUi.startMenu.deviceManager],
										["network-connections", t.dockUi.startMenu.networkConnections],
										["disk-management", t.dockUi.startMenu.diskManagement],
										["computer-management", t.dockUi.startMenu.computerManagement],
										["task-manager", t.dockUi.startMenu.taskManager],
										["settings", t.dockUi.startMenu.settings]
									]
								: [
										["task-manager", t.dockUi.startMenu.taskManager],
										["taskbar-settings", t.dockUi.startMenu.taskbarSettings]
									]
							).map(([action, label]) => (
								<div
									key={action}
									className="menu-item"
									onClick={() => {
										closeMenu();
										invoke("open_system_action", { action }).catch(showActionError);
									}}
								>
									{label}
								</div>
							))}
							<div className="menu-divider" />
						</div>
					)}
					{contextMenu.extra ? (
						<>
							<div
								className="menu-item"
								onClick={() => {
									const extra = contextMenu.extra!;
									closeMenu();
									handleExtraClick(extra);
								}}
							>
								{t.dockUi.menu.open}
							</div>
							{contextMenu.extra.kind === "drive" && contextMenu.extra.removable && (
								<div className="menu-item" onClick={() => ejectExtra(contextMenu.extra!)}>
									{t.dockUi.menu.eject}
								</div>
							)}
							{contextMenu.extra.kind === "drive" && (
								<>
									<div className="menu-divider" />
									<div
										className="menu-item quit"
										onClick={() => hideDriveFromDock(contextMenu.extra!)}
									>
										{t.dockUi.menu.removeFromDock}
									</div>
								</>
							)}
							{contextMenu.extra.kind === "custom" && (
								<>
									<div className="menu-divider" />
									<div
										className="menu-item quit"
										onClick={() => removeExtraFromDock(contextMenu.extra!)}
									>
										{t.dockUi.menu.removeFromDock}
									</div>
								</>
							)}
						</>
					) : contextMenu.taskView ? (
						<>
							<div
								className="menu-item"
								onClick={() => {
									closeMenu();
									openTaskView();
								}}
							>
								{t.dockUi.menu.openTaskView}
							</div>
							<div className="menu-divider" />
							<div className="menu-item" onClick={hideTaskView}>
								{t.dockUi.menu.hideTaskView}
							</div>
						</>
					) : contextMenu.app ? (
						<>
							<div className="menu-item" onClick={() => togglePin(contextMenu.app!)}>
								{contextMenu.app.is_pinned ? t.dockUi.menu.unpinFromDock : t.dockUi.menu.pinToDock}
							</div>
							{contextMenu.app.is_pinned && contextMenu.app.path !== "start" && (
								<>
									<div className="menu-divider" />
									<div
										className="menu-item"
										onClick={() => {
											const isHost = isBrowserHost(contextMenu.app!.path);
											const ck = isHost
												? `${contextMenu.app!.path}:${contextMenu.app!.name.toLowerCase()}`
												: contextMenu.app!.path;
											iconPickerTargetRef.current = ck;
											closeMenu();
											setTimeout(() => {
												document.getElementById("icon-file-input")?.click();
											}, 50);
										}}
									>
										{t.dockUi.menu.changeIcon}
									</div>
									{(() => {
										const isHost = isBrowserHost(contextMenu.app!.path);
										const ck = isHost
											? `${contextMenu.app!.path}:${contextMenu.app!.name.toLowerCase()}`
											: contextMenu.app!.path;
										return customIcons[ck] ? (
											<div
												className="menu-item"
												onClick={() => {
													handleRemoveCustomIcon(contextMenu.app!);
													closeMenu();
												}}
											>
												{t.dockUi.menu.resetIcon}
											</div>
										) : null;
									})()}
								</>
							)}
							<div className="menu-divider" />
							<div
								className="menu-item"
								onClick={() => {
									setShowAddPopup(true);
									closeMenu();
								}}
							>
								{t.dockUi.menu.addAppToDock}
							</div>
							<div
								className="menu-item has-submenu"
								onMouseEnter={() => setActiveSubmenu("zenith")}
								onMouseLeave={() => setActiveSubmenu(null)}
							>
								{t.dockUi.menu.zenithOptions}
								<span className="submenu-arrow">▶</span>
								<div className="submenu">
									<div
										className="menu-item"
										onClick={() => {
											invoke("open_settings_window");
											closeMenu();
										}}
									>
										{t.dockUi.menu.openSettings}
									</div>
									<div className="menu-item" onClick={() => invoke("restart_zenith")}>
										{t.dockUi.menu.restartZenith}
									</div>
									<div
										className="menu-item"
										onClick={() => {
											handleClearIconCache();
											closeMenu();
										}}
									>
										{t.dockUi.menu.clearIconCache}
									</div>
									<div className="menu-divider" />
									<div className="menu-item quit" onClick={() => invoke("quit_zenith")}>
										{t.dockUi.menu.quitZenith}
									</div>
								</div>
							</div>
							{(() => {
								// App actions sit together just above Close, like the taskbar's
								// jump list: the app's tray menus, then a new instance.
								const app = contextMenu.app!;
								const canOpenNew = app.is_running && app.path !== "start";
								if (!app.tray_ids?.length && !canOpenNew) return null;
								return (
									<>
										<div className="menu-divider" />
										{app.tray_ids?.map((id, index, ids) => (
											<div key={id} className="menu-item" onClick={() => void openTrayMenu(id)}>
												{t.dockUi.menu.trayMenuCount(index, ids.length)}
											</div>
										))}
										{canOpenNew && (
											<div
												className="menu-item"
												onClick={() => {
													handleNewInstance(app);
													closeMenu();
												}}
											>
												{t.dockUi.menu.openNewInstance}
											</div>
										)}
										{dockWindowActions && app.is_running && app.hwnd && (
											<>
												<div
													className="menu-item"
													onClick={() => {
														invoke("toggle_window_topmost", { hwnd: app.hwnd }).catch(showActionError);
														closeMenu();
													}}
												>
													{t.dockUi.pinWindow}
												</div>
												<div
													className="menu-item"
													onClick={() => {
														invoke("move_window_to_next_display", { hwnd: app.hwnd }).catch(
															showActionError
														);
														closeMenu();
													}}
												>
													{t.dockUi.moveToNextDisplay}
												</div>
											</>
										)}
										{dockStacksEnabled && app.is_pinned && app.path !== "start" && (
											<>
												<div className="menu-divider" />
												<div
													className="menu-item"
													onClick={() => {
														const next = serializeDockSpacers(
															toggleDockSpacer(dockSpacers, itemKey(app))
														);
														invoke("save_setting", {
															key: "zenith-dock-spacers",
															value: next
														}).catch(showActionError);
														closeMenu();
													}}
												>
													{dockSpacers.includes(itemKey(app))
														? t.dockUi.removeSpacer
														: t.dockUi.addSpacer}
												</div>
												<div
													className="menu-item"
													onClick={() => {
														const next = serializeDockStacks(
															addAppToStack(
																dockStacks,
																itemKey(app),
																dockStacks[0]?.id ?? null,
																t.dockUi.stackDefaultName
															)
														);
														invoke("save_setting", {
															key: "zenith-dock-stacks",
															value: next
														}).catch(showActionError);
														closeMenu();
													}}
												>
													{dockStacks.length > 0 ? t.dockUi.addToStack : t.dockUi.createStack}
												</div>
											</>
										)}
									</>
								);
							})()}
							{contextMenu.app.is_running && !contextMenu.app.is_background && (
								<>
									{contextMenu.app.path === "start" && !contextMenu.app.tray_ids?.length && (
										<div className="menu-divider" />
									)}
									<div
										className="menu-item quit"
										onClick={async () => {
											// Close every window of the item, like the taskbar's
											// "Close all windows", not just the first one.
											const app = contextMenu.app;
											const hwnds =
												app?.all_hwnds?.map(([hwnd]) => hwnd) ?? (app?.hwnd ? [app.hwnd] : []);
											await Promise.all(hwnds.map((hwnd) => invoke("close_window", { hwnd })));
											closeMenu();
										}}
									>
										{contextMenu.app.all_hwnds && contextMenu.app.all_hwnds.length > 1
											? t.dockUi.menu.closeAllWindows(contextMenu.app.all_hwnds.length)
											: t.dockUi.menu.closeWindow}
									</div>
								</>
							)}
						</>
					) : (
						<>
							<div
								className="menu-item"
								onClick={() => {
									setShowAddPopup(true);
									closeMenu();
								}}
							>
								{t.dockUi.menu.addAppToDock}
							</div>
							<div
								className="menu-item has-submenu"
								onMouseEnter={() => setActiveSubmenu("zenith")}
								onMouseLeave={() => setActiveSubmenu(null)}
							>
								{t.dockUi.menu.zenithOptions}
								<span className="submenu-arrow">▶</span>
								<div className="submenu">
									<div
										className="menu-item"
										onClick={() => {
											invoke("open_settings_window");
											closeMenu();
										}}
									>
										{t.dockUi.menu.openSettings}
									</div>
									<div className="menu-item" onClick={() => invoke("restart_zenith")}>
										{t.dockUi.menu.restartZenith}
									</div>
									<div
										className="menu-item"
										onClick={() => {
											handleClearIconCache();
											closeMenu();
										}}
									>
										{t.dockUi.menu.clearIconCache}
									</div>
									<div className="menu-divider" />
									<div className="menu-item quit" onClick={() => invoke("quit_zenith")}>
										{t.dockUi.menu.quitZenith}
									</div>
								</div>
							</div>
						</>
					)}
				</div>
			)}

			<input
				id="icon-file-input"
				type="file"
				accept=".png,.ico,.jpg,.jpeg,.svg,.bmp"
				style={{ display: "none" }}
				onChange={handleIconFileSelect}
			/>

			<AnimatePresence>
				{showAddPopup && (
					<AddAppPopup
						containerRef={popupRef}
						onClose={closePopup}
						onAdd={(app: AppInfo) => {
							togglePin(app);
							closePopup();
						}}
						scale={scale}
						runningApps={activeApps}
						pinned={pinnedApps}
						bottom={popupBottom}
					/>
				)}
			</AnimatePresence>

			<AnimatePresence>
				{toast && (
					<motion.div
						className="dock-toast"
						dir={dir}
						initial={{ opacity: 0, y: 10 }}
						animate={{ opacity: 1, y: 0 }}
						exit={{ opacity: 0, y: 10 }}
						transition={{ duration: 0.2 }}
						style={{ zoom: scale }}
					>
						{toast}
					</motion.div>
				)}
			</AnimatePresence>
		</div>
	);
});

function AddAppPopup({
	onClose,
	onAdd,
	containerRef,
	scale,
	runningApps,
	pinned,
	bottom
}: {
	onClose: () => void;
	onAdd: (app: AppInfo) => void;
	containerRef: React.RefObject<HTMLDivElement | null>;
	scale: number;
	runningApps: AppInfo[];
	pinned: AppInfo[];
	bottom: number;
}) {
	const { t, dir } = useI18n();
	const [apps, setApps] = useState<AppInfo[]>([]);
	const [search, setSearch] = useState("");
	const [debouncedSearch, setDebouncedSearch] = useState("");
	const [loading, setLoading] = useState(true);
	const [listIcons, setListIcons] = useState<Record<string, string>>({});
	const [selectedIndex, setSelectedIndex] = useState(0);
	const inputRef = useRef<HTMLInputElement>(null);
	const listRef = useRef<HTMLDivElement>(null);
	const mountedRef = useRef(false);

	useEffect(() => {
		const timer = setTimeout(() => setDebouncedSearch(search), 150);
		return () => clearTimeout(timer);
	}, [search]);

	useEffect(() => {
		inputRef.current?.focus();
	}, []);

	// Reset selection when search changes
	useEffect(() => {
		setSelectedIndex(0);
	}, [debouncedSearch]);

	// Running, unpinned apps — already in memory, so the default view is
	// instant and relevant instead of the first 20 alphabetical installs.
	// Pinned matching is fuzzy: a pinned .lnk and its running .exe are the
	// same app and must not show up as pinnable again.
	const runningSuggestions = useMemo(
		() => runningApps.filter((a) => a.path !== "start" && !pinned.some((p) => isSameApp(p, a))),
		[runningApps, pinned]
	);

	const sections = useMemo(() => {
		const s = debouncedSearch.trim().toLowerCase();
		// No query: running apps first, then the full installed list.
		// Already-pinned entries are excluded; backend filters helper junk
		// (uninstallers, help/readme entries) out of the scan itself.
		if (!s) {
			const runningIds = new Set(runningSuggestions.map((a) => itemKey(a)));
			const rest = apps
				.filter(
					(a) =>
						a.path !== "start" &&
						!pinned.some((p) => isSameApp(p, a)) &&
						!runningIds.has(itemKey(a))
				)
				.slice(0, 60);
			const out: { title: string | null; items: AppInfo[] }[] = [];
			if (runningSuggestions.length > 0) out.push({ title: t.dockUi.popup.running, items: runningSuggestions });
			if (rest.length > 0) out.push({ title: t.dockUi.popup.allApps, items: rest });
			return out;
		}
		const starts: AppInfo[] = [];
		const contains: AppInfo[] = [];
		for (const a of apps) {
			// Search covers everything, including pinned — unlike the browse
			// view, which skips what's already on the dock.
			if (a.path === "start") continue;
			const n = a.name.toLowerCase();
			if (n.startsWith(s)) starts.push(a);
			else if (n.includes(s)) contains.push(a);
		}
		const byName = (x: AppInfo, y: AppInfo) => x.name.localeCompare(y.name);
		starts.sort(byName);
		contains.sort(byName);
		return [{ title: null, items: [...starts, ...contains].slice(0, 50) }];
	}, [apps, debouncedSearch, pinned, runningSuggestions, t]);

	// Flat selectable list; section headers are not selectable.
	const flat = useMemo(() => sections.flatMap((s) => s.items), [sections]);
	const flatIndex = useMemo(() => new Map(flat.map((a, i) => [a, i])), [flat]);

	// Keep selection in range as results narrow.
	useEffect(() => {
		setSelectedIndex((i) => Math.min(i, Math.max(0, flat.length - 1)));
	}, [flat.length]);

	// Scroll selected item into view on keyboard nav only — never on mount,
	// where it yanks the freshly-opened list and reads as jitter.
	useEffect(() => {
		if (!mountedRef.current) {
			mountedRef.current = true;
			return;
		}
		if (!listRef.current) return;
		const row = listRef.current.querySelector(
			`[data-idx="${selectedIndex}"]`
		) as HTMLElement | null;
		if (row) row.scrollIntoView({ block: "nearest" });
	}, [selectedIndex]);

	useEffect(() => {
		const load = async () => {
			try {
				const res = await invoke<AppInfo[]>("get_installed_apps");
				setApps(res.sort((a, b) => a.name.localeCompare(b.name)));
			} finally {
				setLoading(false);
			}
		};
		load();
	}, []);

	useEffect(() => {
		const handleKeyDown = (e: KeyboardEvent) => {
			if (e.key === "Escape") {
				onClose();
				return;
			}
			if (e.key === "ArrowDown") {
				e.preventDefault();
				setSelectedIndex((i) => Math.min(i + 1, flat.length - 1));
			} else if (e.key === "ArrowUp") {
				e.preventDefault();
				setSelectedIndex((i) => Math.max(i - 1, 0));
			} else if (e.key === "Enter") {
				e.preventDefault();
				const target = flat[selectedIndex];
				if (!target) return;
				// Already on the dock: just dismiss, never pin twice.
				if (pinned.some((p) => isSameApp(p, target))) onClose();
				else onAdd(target);
			}
		};
		const handleMouseDown = (e: MouseEvent) => {
			const popup = containerRef.current;
			if (popup && !popup.contains(e.target as Node)) {
				onClose();
			}
		};
		const handleBlur = () => onClose();
		window.addEventListener("keydown", handleKeyDown);
		window.addEventListener("blur", handleBlur);
		document.addEventListener("mousedown", handleMouseDown, true);
		return () => {
			window.removeEventListener("keydown", handleKeyDown);
			window.removeEventListener("blur", handleBlur);
			document.removeEventListener("mousedown", handleMouseDown, true);
		};
	}, [onClose, containerRef, flat, selectedIndex, onAdd, pinned]);

	// Fetch visible icons in parallel and commit as one batch. The old
	// sequential 20ms-per-icon loop popped icons in one by one, which read as
	// the list shifting after open. Row and icon boxes are fixed-size and
	// images fade in via onLoad, so late icons never move layout.
	useEffect(() => {
		let active = true;
		const targets = flat.slice(0, 25).filter((a) => !listIcons[a.path]);
		if (targets.length === 0) return;
		Promise.all(
			targets.map(async (app) => {
				try {
					const icon = await invoke<string | null>("get_app_icon", { path: app.path });
					return [app.path, icon] as const;
				} catch (err) {
					console.error(err);
					return [app.path, null] as const;
				}
			})
		).then((pairs) => {
			if (!active) return;
			const batch: Record<string, string> = {};
			for (const [path, icon] of pairs) if (icon) batch[path] = icon;
			if (Object.keys(batch).length > 0) setListIcons((prev) => ({ ...prev, ...batch }));
		});
		return () => {
			active = false;
		};
	}, [flat, listIcons]);

	return (
		<div className="add-popup-anchor" style={{ zoom: scale, bottom }}>
			<motion.div
				ref={containerRef}
				className="add-app-popup"
				dir={dir}
				style={{ transformOrigin: "bottom center" }}
				initial={{ opacity: 0, scaleY: 0 }}
				animate={{ opacity: 1, scaleY: 1 }}
				exit={{ opacity: 0, scaleY: 0, transition: { duration: 0.16, ease: "easeIn" } }}
				transition={{
					opacity: { duration: 0.15 },
					scaleY: { type: "spring", stiffness: 300, damping: 28, mass: 0.9 }
				}}
				onClick={(e) => e.stopPropagation()}
			>
				<div className="popup-search-row">
					<svg
						className="popup-search-icon"
						width="14"
						height="14"
						viewBox="0 0 24 24"
						fill="none"
						stroke="currentColor"
						strokeWidth="2"
						strokeLinecap="round"
						strokeLinejoin="round"
					>
						<circle cx="11" cy="11" r="8" />
						<line x1="21" y1="21" x2="16.65" y2="16.65" />
					</svg>
					<input
						ref={inputRef}
						type="text"
						className="popup-search-input"
						placeholder={t.dockUi.popup.searchPlaceholder}
						value={search}
						onChange={(e) => setSearch(e.target.value)}
					/>
				</div>
				<div className="popup-apps-scroll" ref={listRef}>
					{loading ? (
						<div aria-hidden>
							{Array.from({ length: 8 }, (_, i) => (
								<div className="popup-app-row popup-skeleton-row" key={i}>
									<div className="popup-app-icon popup-skeleton-box" />
									<div className="popup-skeleton-line" />
								</div>
							))}
						</div>
					) : flat.length > 0 ? (
						sections.map((sec) => (
							<div key={sec.title ?? "all"}>
								{sec.title && <div className="popup-section-label">{sec.title}</div>}
								{sec.items.map((app) => {
									const gi = flatIndex.get(app) ?? 0;
									const icon = listIcons[app.path];
									const alreadyPinned = pinned.some((p) => isSameApp(p, app));
									return (
										<div
											key={`${app.path}::${app.name}`}
											data-idx={gi}
											className={`popup-app-row${gi === selectedIndex ? " selected" : ""}${alreadyPinned ? " is-pinned" : ""}`}
											onClick={() => (alreadyPinned ? onClose() : onAdd(app))}
											onMouseEnter={() => setSelectedIndex(gi)}
										>
											<div className="popup-app-icon">
												{icon ? (
													<img
														key={icon}
														src={icon}
														alt=""
														draggable={false}
														style={{ opacity: 0 }}
														onLoad={(e) => {
															e.currentTarget.style.opacity = "1";
														}}
													/>
												) : (
													<span className="popup-app-initial">{app.name[0]}</span>
												)}
											</div>
											<span className="popup-app-name">{app.name}</span>
											<span className="popup-app-pin">{alreadyPinned ? "✓" : "+"}</span>
										</div>
									);
								})}
							</div>
						))
					) : (
						<div className="popup-empty">
							{debouncedSearch.trim()
								? t.dockUi.popup.noResults
								: t.dockUi.popup.emptyHint}
						</div>
					)}
				</div>
			</motion.div>
		</div>
	);
}

export default Dock;
