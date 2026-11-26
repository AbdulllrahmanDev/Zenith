import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { getVersion } from "@tauri-apps/api/app";
import { asNotchPanel, type NotchPanel, type NotchPanelMode } from "../types";

export interface UseNotchVisibilityOptions {
	windowLabel: string;
	setWindowLabel: (label: string) => void;
	notchMode: string;
	notchWorkDelay: string;
	showAthanBanner: boolean;
	setIsOpen: React.Dispatch<React.SetStateAction<boolean>>;
	isOpenRef: React.MutableRefObject<boolean>;
	notchPanelModeRef: React.MutableRefObject<NotchPanelMode>;
	restingModeRef: React.MutableRefObject<NotchPanelMode>;
	rememberPanelEnabledRef: React.MutableRefObject<boolean>;
	rememberPanelRef: React.MutableRefObject<(panel: NotchPanel) => void>;
	setNotchPanelMode: React.Dispatch<React.SetStateAction<NotchPanelMode>>;
	isOverlappedRef: React.MutableRefObject<boolean>;
	notchTranslationOpen: boolean;
	notchConverterOpen: boolean;
	notificationBannerOpen?: boolean;
	notchTranslationOpenRef: React.MutableRefObject<boolean>;
	notchConverterOpenRef: React.MutableRefObject<boolean>;
}

export function useNotchVisibility({
	windowLabel,
	setWindowLabel,
	notchMode,
	notchWorkDelay,
	showAthanBanner,
	setIsOpen,
	isOpenRef,
	notchPanelModeRef,
	restingModeRef,
	rememberPanelEnabledRef,
	rememberPanelRef,
	setNotchPanelMode,
	isOverlappedRef,
	notchTranslationOpen,
	notchConverterOpen,
	notificationBannerOpen = false,
	notchTranslationOpenRef,
	notchConverterOpenRef
}: UseNotchVisibilityOptions) {
	const [isNativeVisible, setIsNativeVisible] = useState<boolean>(true);
	const [isVisible, setIsVisible] = useState(true);
	const isVisibleRef = useRef(true);
	isVisibleRef.current = isVisible;

	const [isImpacted, setIsImpacted] = useState(false);
	const [isExpanded, setIsExpanded] = useState(false);
	const [startupAnimating, setStartupAnimating] = useState(false);
	const [isReady, setIsReady] = useState(false);

	const [isHovered, setIsHovered] = useState(false);
	const [isNotchHovered, setIsNotchHovered] = useState(false);
	const [isEdgeHovered, setIsEdgeHovered] = useState(false);
	const isEdgeHoveredRef = useRef(false);
	isEdgeHoveredRef.current = isEdgeHovered;

	const [isOverlapped, setIsOverlapped] = useState(false);
	isOverlappedRef.current = isOverlapped;

	const [interactionState, setInteractionState] = useState<"active" | "grace" | "none">("none");
	const interactionStateRef = useRef(interactionState);
	interactionStateRef.current = interactionState;

	const [eventPeek, setEventPeek] = useState(false);
	const eventPeekTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const triggerEventPeek = useCallback((duration = 3000) => {
		setEventPeek(true);
		if (eventPeekTimeoutRef.current) clearTimeout(eventPeekTimeoutRef.current);
		eventPeekTimeoutRef.current = setTimeout(() => setEventPeek(false), duration);
	}, []);

	useEffect(() => {
		return () => {
			if (eventPeekTimeoutRef.current) clearTimeout(eventPeekTimeoutRef.current);
		};
	}, []);

	const isWorkNeverOverlapped =
		notchMode === "work" && notchWorkDelay === "never" && isOverlapped;
	const isWorkNeverOverlappedRef = useRef(false);
	isWorkNeverOverlappedRef.current = isWorkNeverOverlapped;

	const showAthanBannerRef = useRef(showAthanBanner);
	showAthanBannerRef.current = showAthanBanner;

	const notchPinnedRef = useRef(false);
	const releaseDeferredRef = useRef(false);

	// Shared hover-release, called on DOM hover end and when the backend
	// reports the pointer left the (now click-through) notch window. Closes an
	// open notch, remembering its panel, and returns to the resting mode.
	const releaseNotchHover = useCallback(() => {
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
			setIsOpen(false);
		}
		if (showAthanBannerRef.current) {
			return;
		}
		if (notchPanelModeRef.current === "translator" && notchTranslationOpenRef.current) {
			return;
		}
		if (notchPanelModeRef.current === "converter" && notchConverterOpenRef.current) {
			return;
		}
		setNotchPanelMode((prev) =>
			prev === "music" ||
			prev === "command-center" ||
			prev === "calendar" ||
			prev === "prayer" ||
			prev === "tasks" ||
			prev === "ai-chat" ||
			prev === "status" ||
			prev === "shelf" ||
			prev === "wifi" ||
			prev === "bluetooth"
				? restingModeRef.current
				: prev
		);
	}, [
		isOpenRef,
		notchPanelModeRef,
		rememberPanelEnabledRef,
		rememberPanelRef,
		setIsOpen,
		notchTranslationOpenRef,
		notchConverterOpenRef,
		setNotchPanelMode,
		restingModeRef
	]);

	// Called by views that take typed input; see releaseNotchHover.
	const setNotchPinned = useCallback(
		(pinned: boolean) => {
			notchPinnedRef.current = pinned;
			if (!pinned && releaseDeferredRef.current) {
				releaseDeferredRef.current = false;
				releaseNotchHover();
			}
		},
		[releaseNotchHover]
	);

	// Window identity + secondary window native visibility sync
	useEffect(() => {
		const win = getCurrentWebviewWindow();
		const label = win.label;
		setWindowLabel(label);
		if (!label || label === "main") return;

		let disposed = false;
		const unlisteners: Array<() => void> = [];
		const syncVisible = () => {
			if (disposed) return;
			win.isVisible()
				.then((visible) => {
					if (!disposed) setIsNativeVisible(visible);
				})
				.catch(() => {});
		};
		const track = (promise: Promise<() => void>) => {
			promise
				.then((fn) => {
					if (disposed) fn();
					else unlisteners.push(fn);
				})
				.catch(() => {});
		};

		syncVisible();
		window.addEventListener("resize", syncVisible);
		document.addEventListener("visibilitychange", syncVisible);
		track(
			listen<{ target?: string } | boolean>("notch-edge-hover", (event) => {
				const payload = event.payload;
				if (
					typeof payload === "object" &&
					payload !== null &&
					payload.target &&
					payload.target !== label
				) {
					return;
				}
				syncVisible();
			})
		);
		track(listen("settings-changed", syncVisible));
		track(listen("settings-external-changed", syncVisible));
		const fallbackInterval = setInterval(syncVisible, 15000);

		return () => {
			disposed = true;
			clearInterval(fallbackInterval);
			window.removeEventListener("resize", syncVisible);
			document.removeEventListener("visibilitychange", syncVisible);
			for (const unlisten of unlisteners) unlisten();
		};
	}, [setWindowLabel]);

	const effectiveEdgeHovered = isEdgeHovered && !isWorkNeverOverlapped;
	const isAnyInteraction =
		isHovered ||
		isNotchHovered ||
		effectiveEdgeHovered ||
		eventPeek ||
		notchTranslationOpen ||
		notchConverterOpen ||
		notificationBannerOpen;
	const isHidden =
		!startupAnimating &&
		!showAthanBanner &&
		!notchTranslationOpen &&
		!notchConverterOpen &&
		!notificationBannerOpen &&
		(notchMode === "smart" || notchMode === "work") &&
		isOverlapped &&
		interactionState === "none";

	useEffect(() => {
		if (isAnyInteraction) {
			setInteractionState("active");
		} else if (interactionStateRef.current !== "none") {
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

	// Tell the backend whether the notch is actually on screen so a hidden
	// notch (smart/peek mode) stays click-through instead of swallowing clicks
	// in its footprint.
	useEffect(() => {
		if (windowLabel) {
			invoke("set_notch_visible", { visible: isVisible && !isHidden }).catch(() => {});
		}
	}, [isVisible, isHidden, windowLabel]);

	// Startup / splash gating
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

		let disposed = false;
		const revealTimers: Array<ReturnType<typeof setTimeout>> = [];
		let pollInterval: ReturnType<typeof setInterval> | undefined;
		let cleanupSplash: (() => void) | undefined;

		const proceedWithStartup = () => {
			const checkVisibility = async () => {
				if (disposed) return false;
				try {
					const win = getCurrentWebviewWindow();
					const visible = await win.isVisible();
					if (visible && !disposed) {
						setStartupAnimating(true);
						setIsReady(true);
						// The window is shown here; WebView2 may only create its
						// render child now, so refresh the drop targets.
						invoke("setup_shelf_drop").catch(() => {});
						revealTimers.push(
							setTimeout(() => {
								if (!disposed) {
									setIsImpacted(true);
									setIsExpanded(true);
								}
							}, 240)
						);
						revealTimers.push(
							setTimeout(() => {
								if (!disposed) setStartupAnimating(false);
							}, 4000)
						);
						return true;
					}
				} catch {}
				return false;
			};

			let attempts = 0;
			const interval = setInterval(async () => {
				if (disposed) {
					clearInterval(interval);
					return;
				}
				attempts++;
				if (await checkVisibility()) {
					clearInterval(interval);
				} else if (attempts > 20) {
					clearInterval(interval);
				}
			}, 200);

			checkVisibility();
			return interval;
		};

		// Mirror Overlay.tsx's splash decision so we only wait when a splash will actually fire.
		const firstRun = localStorage.getItem("zenith-first-run") === null;
		const storedVersion = localStorage.getItem("zenith-app-version");

		const waitForSplash = () => {
			let cleanedUp = false;
			let started = false;
			let unlistenFn: (() => void) | undefined;
			const stopSplashListener = () => {
				unlistenFn?.();
				unlistenFn = undefined;
			};
			listen("splash-done", () => {
				if (cleanedUp || started || disposed) return;
				started = true;
				pollInterval = proceedWithStartup();
				stopSplashListener();
			})
				.then((fn) => {
					if (cleanedUp || started || disposed) fn();
					else unlistenFn = fn;
				})
				.catch(() => {});
			const safetyTimer = setTimeout(() => {
				if (cleanedUp || started || disposed) return;
				started = true;
				pollInterval = proceedWithStartup();
				stopSplashListener();
			}, 6000);
			return () => {
				cleanedUp = true;
				clearTimeout(safetyTimer);
				stopSplashListener();
			};
		};

		if (firstRun || storedVersion === null) {
			cleanupSplash = waitForSplash();
		} else {
			getVersion()
				.then((currentVersion) => {
					if (disposed) return;
					if (storedVersion !== currentVersion) {
						cleanupSplash = waitForSplash();
					} else {
						pollInterval = proceedWithStartup();
					}
				})
				.catch(() => {
					if (!disposed) pollInterval = proceedWithStartup();
				});
		}

		return () => {
			disposed = true;
			cleanupSplash?.();
			if (pollInterval) clearInterval(pollInterval);
			for (const timer of revealTimers) clearTimeout(timer);
		};
	}, [windowLabel]);

	// Visibility, overlap, edge-hover, pointer-left listeners (all with disposed guards)
	useEffect(() => {
		const preventContext = (e: MouseEvent) => e.preventDefault();
		document.addEventListener("contextmenu", preventContext);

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

		track(
			listen<boolean>("visibility-change", (event) => {
				if (!disposed) setIsVisible(event.payload);
			})
		);

		track(
			listen<any>("notch-overlap", (event) => {
				if (disposed) return;
				const payload = event.payload;
				if (typeof payload === "object" && payload !== null) {
					if (payload.target && payload.target !== windowLabel) return;
					setIsOverlapped(Boolean(payload.overlapped));
				} else {
					setIsOverlapped(Boolean(payload));
				}
			})
		);

		track(
			listen<boolean | { target?: string; hovered: boolean; in_top_span?: boolean }>(
				"notch-edge-hover",
				(event) => {
					if (disposed) return;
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
							setIsHovered(true);
						}
					} else {
						if (payload && isWorkNeverOverlappedRef.current) {
							setIsEdgeHovered(false);
							return;
						}
						setIsEdgeHovered(payload);
						if (payload) {
							releaseDeferredRef.current = false;
							setIsHovered(true);
						}
					}
				}
			)
		);

		// The backend emits this when the window flips to click-through while
		// the webview still thinks the pointer is inside the notch (it cannot
		// receive the mouseleave once the window is click-through).
		track(
			listen<any>("notch-pointer-left", (event) => {
				if (disposed) return;
				if (event?.payload && typeof event.payload === "object" && event.payload.target) {
					if (event.payload.target !== windowLabel) return;
				}
				releaseNotchHover();
			})
		);

		return () => {
			disposed = true;
			for (const unlisten of unlisteners) unlisten();
			document.removeEventListener("contextmenu", preventContext);
		};
	}, [windowLabel, releaseNotchHover]);

	return {
		isNativeVisible,
		isVisible,
		isVisibleRef,
		isHidden,
		isImpacted,
		isExpanded,
		isReady,
		isHovered,
		setIsHovered,
		isNotchHovered,
		setIsNotchHovered,
		isEdgeHoveredRef,
		isOverlappedRef,
		eventPeek,
		triggerEventPeek,
		setIsOpen,
		releaseDeferredRef,
		releaseNotchHover,
		setNotchPinned
	};
}
