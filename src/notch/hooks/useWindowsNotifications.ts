import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSetting } from "../../settings/settingsStore";

export interface WindowsNotificationAction {
	label: string;
	arguments: string;
	activationType: string;
}

export interface WindowsNotificationItem {
	id: number;
	appId: string;
	appName: string;
	title: string;
	body: string;
	attribution?: string | null;
	launchArgs?: string | null;
	activationType: string;
	actions: WindowsNotificationAction[];
	arrivalTimeMs: number;
	isTest: boolean;
}

export interface UseWindowsNotificationsOptions {
	windowLabel: string;
	notificationsEnabled: boolean;
	notificationsNotchEnabled: boolean;
	notificationsSilent: boolean;
	isHovered: boolean;
	isNotchHovered: boolean;
	isVisible: boolean;
	canShowBanner: boolean;
	notchMode: string;
	triggerEventPeek: (duration?: number) => void;
}

const BANNER_TIMEOUT_MS = 5000;
const WORK_MODE_BANNER_TIMEOUT_MS = 1000;
const MAX_QUEUED_BANNERS = 5;

function playNotificationChime(): void {
	try {
		const AudioCtx =
			window.AudioContext ||
			(window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
		if (!AudioCtx) return;
		const ctx = new AudioCtx();
		const now = ctx.currentTime;

		const playTone = (freq: number, start: number, duration: number, peakGain: number) => {
			const osc = ctx.createOscillator();
			const gain = ctx.createGain();
			osc.type = "sine";
			osc.frequency.setValueAtTime(freq, start);
			gain.gain.setValueAtTime(0.0001, start);
			gain.gain.exponentialRampToValueAtTime(peakGain, start + 0.015);
			gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);
			osc.connect(gain);
			gain.connect(ctx.destination);
			osc.start(start);
			osc.stop(start + duration + 0.02);
		};

		playTone(587.33, now, 0.14, 0.055);
		playTone(880, now + 0.09, 0.22, 0.05);

		window.setTimeout(() => {
			void ctx.close().catch(() => {});
		}, 600);
	} catch {
		// WebAudio may be unavailable in restricted contexts; ignore silently.
	}
}

export function useWindowsNotifications({
	windowLabel,
	notificationsEnabled,
	notificationsNotchEnabled,
	notificationsSilent,
	isHovered,
	isNotchHovered,
	isVisible,
	canShowBanner,
	notchMode,
	triggerEventPeek
}: UseWindowsNotificationsOptions) {
	const [notifications, setNotifications] = useState<WindowsNotificationItem[]>([]);
	const [activeBanner, setActiveBanner] = useState<WindowsNotificationItem | null>(null);
	const [bannerDurationMs, setBannerDurationMs] = useState<number>(BANNER_TIMEOUT_MS);
	const [bannerRemainingMs, setBannerRemainingMs] = useState<number>(BANNER_TIMEOUT_MS);

	const bannerQueueRef = useRef<WindowsNotificationItem[]>([]);
	const activeBannerRef = useRef<WindowsNotificationItem | null>(null);
	activeBannerRef.current = activeBanner;
	const bannerDefaultMsRef = useRef<number>(BANNER_TIMEOUT_MS);
	const bannerRemainingMsRef = useRef<number>(BANNER_TIMEOUT_MS);

	const enabledRef = useRef(notificationsEnabled);
	enabledRef.current = notificationsEnabled;
	const notchEnabledRef = useRef(notificationsNotchEnabled);
	notchEnabledRef.current = notificationsNotchEnabled;
	const silentRef = useRef(notificationsSilent);
	silentRef.current = notificationsSilent;
	const isVisibleRef = useRef(isVisible);
	isVisibleRef.current = isVisible;
	const canShowBannerRef = useRef(canShowBanner);
	canShowBannerRef.current = canShowBanner;
	const triggerEventPeekRef = useRef(triggerEventPeek);
	triggerEventPeekRef.current = triggerEventPeek;
	const notchModeRef = useRef(notchMode);
	notchModeRef.current = notchMode;
	const mutedAppsJson = useSetting("zenith-notifications-muted-apps");
	const mutedAppsSet = useMemo(() => {
		try {
			const parsed = JSON.parse(mutedAppsJson);
			return new Set<string>(
				Array.isArray(parsed)
					? parsed.map((s) => String(s).trim().toLowerCase()).filter(Boolean)
					: []
			);
		} catch {
			return new Set<string>();
		}
	}, [mutedAppsJson]);
	const mutedAppsRef = useRef(mutedAppsSet);
	mutedAppsRef.current = mutedAppsSet;
	const effectiveBannerDurationMs = useCallback(
		() => (notchModeRef.current === "work" ? WORK_MODE_BANNER_TIMEOUT_MS : bannerDefaultMsRef.current),
		[]
	);

	const isPrimaryNotch = windowLabel === "main";

	useEffect(() => {
		if (!isPrimaryNotch) return;
		invoke<number>("get_windows_notification_duration_secs")
			.then((secs) => {
				if (typeof secs === "number" && secs >= 3) {
					bannerDefaultMsRef.current = secs * 1000;
				}
			})
			.catch(() => {});
	}, [isPrimaryNotch]);

	// Sync delivery & suppression mode to Rust backend.
	useEffect(() => {
		if (!isPrimaryNotch) return;
		invoke("set_windows_notifications_mode", {
			enabled: notificationsEnabled,
			notchOnly: notificationsNotchEnabled,
			silent: notificationsSilent
		}).catch(() => {});
	}, [isPrimaryNotch, notificationsEnabled, notificationsNotchEnabled, notificationsSilent]);

	// Clear active/queued banners if disabled, notch-delivery disabled, or hidden by fullscreen.
	useEffect(() => {
		if (!notificationsEnabled || !notificationsNotchEnabled || !isVisible) {
			bannerQueueRef.current = [];
			bannerRemainingMsRef.current = BANNER_TIMEOUT_MS;
			setBannerDurationMs(BANNER_TIMEOUT_MS);
			setActiveBanner(null);
		}
	}, [notificationsEnabled, notificationsNotchEnabled, isVisible]);

	// Clear an active banner cleanly if the user opens another panel or Athan interrupts.
	useEffect(() => {
		if (!canShowBanner && activeBanner !== null) {
			bannerRemainingMsRef.current = BANNER_TIMEOUT_MS;
			setBannerDurationMs(BANNER_TIMEOUT_MS);
			setActiveBanner(null);
		}
	}, [canShowBanner, activeBanner]);

	// Promote queued banners whenever the Notch is free to show one.
	useEffect(() => {
		if (
			!isPrimaryNotch ||
			!canShowBanner ||
			activeBanner !== null ||
			!notificationsEnabled ||
			!notificationsNotchEnabled ||
			!isVisible ||
			bannerQueueRef.current.length === 0
		) {
			return;
		}
		const next = bannerQueueRef.current.shift() ?? null;
		if (next) {
			const dur = effectiveBannerDurationMs();
			bannerRemainingMsRef.current = dur;
			setBannerDurationMs(dur);
			setBannerRemainingMs(dur);
			setActiveBanner(next);
			triggerEventPeekRef.current(dur + 200);
		}
	}, [
		isPrimaryNotch,
		canShowBanner,
		activeBanner,
		notificationsEnabled,
		notificationsNotchEnabled,
		isVisible
	]);

	// Load initial notifications and subscribe to live Windows notification events.
	useEffect(() => {
		let disposed = false;
		const unlisteners: Array<() => void> = [];

		const refresh = () => {
			invoke<WindowsNotificationItem[]>("get_windows_notifications")
				.then((items) => {
					if (!disposed) {
						setNotifications(Array.isArray(items) ? items : []);
					}
				})
				.catch(() => {});
		};

		refresh();

		const track = (promise: Promise<() => void>) => {
			promise
				.then((fn) => {
					if (disposed) fn();
					else unlisteners.push(fn);
				})
				.catch(() => {});
		};

		track(
			listen<WindowsNotificationItem>("windows-notification-added", (ev) => {
				if (disposed || !ev.payload) return;
				const item = ev.payload;

				setNotifications((prev) =>
					[item, ...prev.filter((existing) => existing.id !== item.id)].slice(0, 30)
				);

				if (
					!isPrimaryNotch ||
					!enabledRef.current ||
					!notchEnabledRef.current ||
					!isVisibleRef.current ||
					mutedAppsRef.current.has(item.appName.trim().toLowerCase())
				) {
					return;
				}

				if (!silentRef.current) {
					playNotificationChime();
				}

				if (canShowBannerRef.current && activeBannerRef.current === null) {
					const dur = effectiveBannerDurationMs();
					bannerRemainingMsRef.current = dur;
					setBannerDurationMs(dur);
					setBannerRemainingMs(dur);
					setActiveBanner(item);
					triggerEventPeekRef.current(dur + 200);
				} else {
					const filtered = bannerQueueRef.current.filter((q) => q.id !== item.id);
					filtered.push(item);
					if (filtered.length > MAX_QUEUED_BANNERS) {
						filtered.shift();
					}
					bannerQueueRef.current = filtered;
				}
			})
		);

		track(
			listen("windows-notification-list-changed", () => {
				if (!disposed) refresh();
			})
		);

		return () => {
			disposed = true;
			for (const unlisten of unlisteners) unlisten();
		};
	}, [isPrimaryNotch]);

	const dismissBanner = useCallback(() => {
		const dur = effectiveBannerDurationMs();
		bannerRemainingMsRef.current = dur;
		setBannerDurationMs(dur);
		setBannerRemainingMs(dur);
		setActiveBanner(null);
	}, [effectiveBannerDurationMs]);

	// Auto-dismiss active banner after Windows' configured duration, pausing while hovered.
	useEffect(() => {
		if (!activeBanner || !canShowBanner || isHovered || isNotchHovered) {
			return;
		}
		const tickMs = 200;
		const timer = window.setInterval(() => {
			const next = Math.max(0, bannerRemainingMsRef.current - tickMs);
			bannerRemainingMsRef.current = next;
			setBannerRemainingMs(next);
			if (next <= 0) {
				window.clearInterval(timer);
				dismissBanner();
			}
		}, tickMs);

		return () => {
			window.clearInterval(timer);
		};
	}, [activeBanner?.id, canShowBanner, isHovered, isNotchHovered, dismissBanner]);

	const dismissNotification = useCallback(async (id: number) => {
		setNotifications((prev) => prev.filter((item) => item.id !== id));
		bannerQueueRef.current = bannerQueueRef.current.filter((item) => item.id !== id);
		setActiveBanner((prev) => (prev?.id === id ? null : prev));
		try {
			await invoke("dismiss_windows_notification", { id });
		} catch (err) {
			console.error("Failed to dismiss notification:", err);
		}
	}, []);

	const clearAllNotifications = useCallback(async () => {
		setNotifications([]);
		bannerQueueRef.current = [];
		bannerRemainingMsRef.current = BANNER_TIMEOUT_MS;
		setBannerDurationMs(BANNER_TIMEOUT_MS);
		setActiveBanner(null);
		try {
			await invoke("clear_all_windows_notifications");
		} catch (err) {
			console.error("Failed to clear notifications:", err);
		}
	}, []);

	const activateNotification = useCallback(
		async (item: WindowsNotificationItem, action?: WindowsNotificationAction) => {
			if (
				action &&
				(action.activationType === "dismiss" || action.arguments === "zenith:dismiss")
			) {
				await dismissNotification(item.id);
				return;
			}
			setActiveBanner((prev) => (prev?.id === item.id ? null : prev));
			bannerRemainingMsRef.current = BANNER_TIMEOUT_MS;
			setBannerDurationMs(BANNER_TIMEOUT_MS);
			try {
				await invoke("activate_windows_notification", {
					appId: item.appId,
					launchArgs: item.launchArgs ?? null,
					actionArgs: action ? action.arguments : null,
					activationType: action ? action.activationType : item.activationType
				});
			} catch (err) {
				console.error("Failed to activate notification:", err);
			}
		},
		[dismissNotification]
	);

	return {
		notifications,
		activeBanner,
		bannerDurationMs,
		bannerRemainingMs,
		dismissBanner,
		dismissNotification,
		clearAllNotifications,
		activateNotification
	};
}
