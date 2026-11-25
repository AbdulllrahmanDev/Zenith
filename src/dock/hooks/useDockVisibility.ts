import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { reloadIfMirrorWasStale } from "../../hooks/settingsMirror";
import { useSettingsSync } from "../../hooks/useSettingsSync";

const currentWindow = getCurrentWebviewWindow();

export interface UseDockVisibilityOptions {
	hasContextMenu: boolean;
	showAddPopup: boolean;
	nativeMenuOpen: boolean;
}

export function useDockVisibility({
	hasContextMenu,
	showAddPopup,
	nativeMenuOpen
}: UseDockVisibilityOptions) {
	const [dockMode, setDockMode] = useState(() => {
		const raw = localStorage.getItem("zenith-dock-mode") || "smart";
		if (raw === "auto-hide") return "smart";
		return raw;
	});
	const [dockPreviewEnabled, setDockPreviewEnabled] = useState(
		() => localStorage.getItem("zenith-dock-preview-enabled") !== "false"
	);
	const [dockIconOnly, setDockIconOnly] = useState(
		() => localStorage.getItem("zenith-dock-icon-only") === "true"
	);
	const [dockSeparatorEnabled, setDockSeparatorEnabled] = useState(
		() => localStorage.getItem("zenith-dock-separator-enabled") !== "false"
	);
	const [dockAdaptive, setDockAdaptive] = useState(
		() => localStorage.getItem("zenith-dock-adaptive") === "true"
	);
	const [dockIsolation, setDockIsolation] = useState(
		() => localStorage.getItem("zenith-dock-isolation") === "true"
	);
	const [currentMonitorId, setCurrentMonitorId] = useState<string | null>(null);
	const [dockTaskView, setDockTaskView] = useState(
		() => localStorage.getItem("zenith-dock-task-view") === "true"
	);
	const [startIcon, setStartIcon] = useState(
		() => localStorage.getItem("zenith-start-icon") || "default"
	);
	const [dockExtrasPosition, setDockExtrasPosition] = useState(
		() => localStorage.getItem("zenith-dock-extras-position") || "off"
	);
	const [dockExtrasRevision, setDockExtrasRevision] = useState(0);
	const [scale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("zenith-scale") || "1.0")
	);

	const [isMaximized, setIsMaximized] = useState(false);
	const [isDockHovered, setIsDockHovered] = useState(false);
	const [isEdgeHovered, setIsEdgeHovered] = useState(false);
	const [isOverlapped, setIsOverlapped] = useState(false);
	const [isVisible, setIsVisible] = useState(true);
	const [isReady, setIsReady] = useState(false);
	const [isImpacted, setIsImpacted] = useState(false);
	const [isExpanded, setIsExpanded] = useState(false);
	const [startupAnimating, setStartupAnimating] = useState(false);
	const [viewportWidth, setViewportWidth] = useState(() => window.innerWidth);

	useEffect(() => {
		const onResize = () => setViewportWidth(window.innerWidth);
		window.addEventListener("resize", onResize);
		return () => window.removeEventListener("resize", onResize);
	}, []);

	useEffect(() => {
		if (!isReady || !dockIsolation || !isVisible) return;
		let cancelled = false;
		const updateCurrentMonitor = async () => {
			try {
				const { currentMonitor } = await import("@tauri-apps/api/window");
				const mon = await currentMonitor();
				if (!cancelled && mon?.name) {
					setCurrentMonitorId(mon.name);
				}
			} catch (_) {}
		};
		updateCurrentMonitor();
		window.addEventListener("resize", updateCurrentMonitor);
		const interval = setInterval(updateCurrentMonitor, 3000);
		return () => {
			cancelled = true;
			window.removeEventListener("resize", updateCurrentMonitor);
			clearInterval(interval);
		};
	}, [isReady, dockIsolation, isVisible]);

	const isCurrentlyHovered = isDockHovered || isEdgeHovered;
	const [interactionState, setInteractionState] = useState<"active" | "grace" | "none">("none");
	const interactionStateRef = useRef(interactionState);
	interactionStateRef.current = interactionState;
	const isAnyInteraction = isCurrentlyHovered || hasContextMenu || showAddPopup || nativeMenuOpen;

	useEffect(() => {
		if (isAnyInteraction) {
			setInteractionState("active");
		} else if (interactionStateRef.current !== "none") {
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
		dockAdaptive && dockMode === "fixed" && isMaximized && isExpanded && !isHidden && isVisible;
	// Nearly full width — 24px margin per side at the visual (scaled) size.
	// Pre-transform: visual = width * scale, so width = (viewport - 48*scale) / scale.
	const adaptiveWidth = (viewportWidth - 48 * scale) / scale;

	useEffect(() => {
		let cleared = false;
		const revealTimers: Array<ReturnType<typeof setTimeout>> = [];

		const checkVisibility = async (): Promise<boolean> => {
			if (cleared) return false;
			try {
				const visible = await currentWindow.isVisible();
				if (visible && !cleared) {
					setStartupAnimating(true);
					setIsReady(true);
					revealTimers.push(setTimeout(() => setIsImpacted(true), 280));
					revealTimers.push(setTimeout(() => setIsExpanded(true), 350));
					revealTimers.push(setTimeout(() => setStartupAnimating(false), 1500));
					return true;
				}
			} catch (_) {}
			return false;
		};

		// Keep polling until visible. Back off heavily after initial startup to
		// avoid burning CPU with IPC calls on inactive monitors or disabled docks.
		let attempts = 0;
		let slowInterval: ReturnType<typeof setInterval> | null = null;
		let interval: ReturnType<typeof setInterval> | null = null;
		const stopChecking = () => {
			if (interval) {
				clearInterval(interval);
				interval = null;
			}
			if (slowInterval) {
				clearInterval(slowInterval);
				slowInterval = null;
			}
			cleared = true;
		};

		interval = setInterval(async () => {
			if (cleared) return;
			attempts++;
			if (await checkVisibility()) {
				stopChecking();
			} else if (attempts > 20) {
				if (interval) {
					clearInterval(interval);
					interval = null;
				}
				slowInterval = setInterval(async () => {
					if (cleared) return;
					if (await checkVisibility()) {
						stopChecking();
					}
				}, 15000);
			}
		}, 300);

		const onWindowChange = () => {
			if (cleared) return;
			void checkVisibility().then((ok) => {
				if (ok) stopChecking();
			});
		};
		window.addEventListener("resize", onWindowChange);

		// Also attempt immediately
		checkVisibility().then((ok) => {
			if (ok) stopChecking();
		});

		return () => {
			stopChecking();
			window.removeEventListener("resize", onWindowChange);
			for (const t of revealTimers) clearTimeout(t);
		};
	}, []);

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

		const init = async () => {
			const settings = await invoke<Record<string, unknown>>("load_settings").catch(
				(): Record<string, unknown> => ({})
			);
			if (disposed) return;
			if (await reloadIfMirrorWasStale(settings)) return;
			if (disposed) return;
			const getVal = (key: string, fallback: string | null = null) => {
				const val = settings[key];
				if (val !== undefined && val !== null) return String(val);
				const local = localStorage.getItem(key);
				if (local !== null) return local;
				return fallback;
			};

			const dMode = getVal("zenith-dock-mode", "smart");
			if (dMode) {
				const mapped = dMode === "auto-hide" ? "smart" : dMode;
				setDockMode(mapped);
			}

			const preview = getVal("zenith-dock-preview-enabled", "true");
			setDockPreviewEnabled(preview === "true");

			const iconOnly = getVal("zenith-dock-icon-only", "false");
			setDockIconOnly(iconOnly === "true");

			const separator = getVal("zenith-dock-separator-enabled", "true");
			setDockSeparatorEnabled(separator === "true");

			const adaptive = getVal("zenith-dock-adaptive", "false");
			setDockAdaptive(adaptive === "true");
			const isolation = getVal("zenith-dock-isolation", "false");
			setDockIsolation(isolation === "true");
			setDockTaskView(getVal("zenith-dock-task-view", "false") === "true");

			const startIconVal = getVal("zenith-start-icon", "default") || "default";
			setStartIcon(startIconVal);

			const extrasPosition = getVal("zenith-dock-extras-position", "off");
			if (extrasPosition) setDockExtrasPosition(extrasPosition);

			const scaleVal = getVal("zenith-scale");
			if (scaleVal !== null) setScale(parseFloat(scaleVal));
		};
		init();

		track(
			listen<boolean>("dock-overlap", (event) => {
				setIsOverlapped(event.payload);
			})
		);

		track(
			listen<boolean | { target?: string; hovered: boolean }>("dock-edge-hover", (event) => {
				const payload = event.payload;
				if (typeof payload === "object" && payload !== null) {
					if (payload.target && payload.target !== currentWindow.label) {
						return;
					}
					setIsEdgeHovered(payload.hovered);
				} else {
					setIsEdgeHovered(payload);
				}
			})
		);

		track(
			listen<boolean>("visibility-change", (event) => {
				setIsVisible(event.payload);
			})
		);

		track(
			listen<boolean>("dock-maximized", (event) => {
				setIsMaximized(event.payload);
			})
		);

		return () => {
			disposed = true;
			for (const unlisten of unlisteners) unlisten();
		};
	}, []);

	useSettingsSync({
		"zenith-dock-mode": setDockMode,
		"zenith-dock-preview-enabled": setDockPreviewEnabled,
		"zenith-dock-icon-only": setDockIconOnly,
		"zenith-dock-separator-enabled": setDockSeparatorEnabled,
		"zenith-dock-adaptive": setDockAdaptive,
		"zenith-dock-isolation": setDockIsolation,
		"zenith-dock-task-view": setDockTaskView,
		"zenith-start-icon": setStartIcon,
		"zenith-scale": setScale,
		"zenith-dock-extras-position": setDockExtrasPosition,
		"zenith-dock-extras-drives": () => setDockExtrasRevision((r) => r + 1),
		"zenith-dock-extras-recycle-bin": () => setDockExtrasRevision((r) => r + 1),
		"zenith-dock-extras-hidden-drives": () => setDockExtrasRevision((r) => r + 1),
		"zenith-dock-extras-folders": () => setDockExtrasRevision((r) => r + 1),
		"zenith-dock-extras-custom-folders": () => setDockExtrasRevision((r) => r + 1)
	});

	useEffect(() => {
		// Only report true dock-window hover, not the edge-hover from Rust,
		// to avoid a feedback loop that keeps the dock open.
		invoke("set_dock_hovered", { hovered: isDockHovered }).catch(() => {});
	}, [isDockHovered]);

	return {
		dockMode,
		dockPreviewEnabled,
		dockIconOnly,
		dockSeparatorEnabled,
		dockIsolation,
		currentMonitorId,
		dockTaskView,
		setDockTaskView,
		startIcon,
		dockExtrasPosition,
		dockExtrasRevision,
		scale,
		viewportWidth,
		isDockHovered,
		setIsDockHovered,
		isVisible,
		isReady,
		isImpacted,
		isExpanded,
		isHidden,
		isAdaptive,
		adaptiveWidth
	};
}
