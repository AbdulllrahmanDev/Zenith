import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import type { ConverterPhase } from "../../components/ConverterDonut";
import { useTrailingThrottle } from "../../hooks/useTrailingThrottle";
import type { OverlayMode, RadialPosition } from "../types";

export interface UseOverlayModeOptions {
	volumeOverlayEnabled: boolean;
	brightnessOverlayEnabled: boolean;
	volumeOverlayEnabledRef: React.MutableRefObject<boolean>;
	volumeEdgeEnabledRef: React.MutableRefObject<boolean>;
	brightnessOverlayEnabledRef: React.MutableRefObject<boolean>;
	brightnessEdgeEnabledRef: React.MutableRefObject<boolean>;
	mouseRadialEnabledRef: React.MutableRefObject<boolean>;
}

export function useOverlayMode({
	volumeOverlayEnabled,
	brightnessOverlayEnabled,
	volumeOverlayEnabledRef,
	volumeEdgeEnabledRef,
	brightnessOverlayEnabledRef,
	brightnessEdgeEnabledRef,
	mouseRadialEnabledRef
}: UseOverlayModeOptions) {
	const [mode, setMode] = useState<OverlayMode>("idle");
	const [updateStatus, setUpdateStatus] = useState<string>("checking");
	const [updateProgress, setUpdateProgress] = useState(0);
	const [radialPosition, setRadialPosition] = useState<RadialPosition>({ x: 0, y: 0 });
	const [volume, setVolume] = useState(0.5);
	const [isMuted, setIsMuted] = useState(false);
	const [mixerExpanded, setMixerExpanded] = useState(false);
	const [brightness, setBrightness] = useState(50);
	const [converterPhase, setConverterPhase] = useState<ConverterPhase>("idle");

	const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const hideWindowTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const splashActiveRef = useRef(false);
	const mixerExpandedRef = useRef(false);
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

	// Seed the HUD with the live system volume; the system worker's only
	// startup event fires before this webview can register listeners.
	useEffect(() => {
		let disposed = false;
		invoke<{ volume: number; is_muted: boolean }>("get_volume_state")
			.then((state) => {
				if (disposed) return;
				setVolume(state.volume);
				setIsMuted(state.is_muted);
			})
			.catch(() => {});
		return () => {
			disposed = true;
		};
	}, []);

	// Splash detection on startup
	useEffect(() => {
		let disposed = false;
		let splashTimer: ReturnType<typeof setTimeout> | null = null;
		const firstRun = localStorage.getItem("zenith-first-run") === null;
		const storedVersion = localStorage.getItem("zenith-app-version");

		const showSplash = (version?: string) => {
			if (disposed) return;
			splashActiveRef.current = true;
			setMode("splash");
			invoke("set_splash_fullscreen", { fullscreen: true });
			if (version) localStorage.setItem("zenith-app-version", version);
			splashTimer = setTimeout(() => emit("splash-done"), 2800);
		};

		// First run or old version without version key — splash immediately
		if (firstRun || storedVersion === null) {
			showSplash();
			// Still try to store the version in the background
			getVersion()
				.then((v) => localStorage.setItem("zenith-app-version", v))
				.catch(() => {});
		} else {
			// Has version key — check if it matches
			getVersion()
				.then((currentVersion) => {
					if (disposed) return;
					if (storedVersion !== currentVersion) {
						showSplash(currentVersion);
					} else {
						emit("splash-done");
					}
				})
				.catch(() => {
					// Version check failed — let Zenith start
					if (!disposed) emit("splash-done");
				});
		}

		return () => {
			disposed = true;
			if (splashTimer) clearTimeout(splashTimer);
		};
	}, []);

	const onSplashComplete = useCallback(() => {
		localStorage.setItem("zenith-first-run", "done");
		setTimeout(() => {
			splashActiveRef.current = false;
			setMode("idle");
			invoke("set_splash_fullscreen", { fullscreen: false });
		}, 300);
	}, []);

	// ── Event Listeners (registered once; ref-backed settings) ──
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
			listen<{ volume: number; is_muted: boolean }>("volume-change", (event) => {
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
			listen<{ brightness: number }>("brightness-change", (event) => {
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
			if (timeoutRef.current) clearTimeout(timeoutRef.current);
		};
	}, [
		resetHideTimeout,
		volumeOverlayEnabledRef,
		volumeEdgeEnabledRef,
		brightnessOverlayEnabledRef,
		brightnessEdgeEnabledRef,
		mouseRadialEnabledRef
	]);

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
			void syncWindow();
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

	return {
		mode,
		setMode,
		updateStatus,
		updateProgress,
		radialPosition,
		volume,
		isMuted,
		mixerExpanded,
		mixerExpandedRef,
		brightness,
		converterPhase,
		converterForceRegionRef,
		onSplashComplete,
		handleVolumeChange,
		handleMixerExpandedChange,
		collapseMixer,
		handleBrightnessChange,
		handleConverterPhaseChange
	};
}
