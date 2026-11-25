import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { onPixelRatioChange, type NotchPosition } from "../../windowRegion";
import { currentNotchScreenFactor } from "../../notchScale";
import { useSettingsSync } from "../../hooks/useSettingsSync";
import { reloadIfMirrorWasStale } from "../../hooks/settingsMirror";
import type { WidgetConfig } from "../../components/StatusWidgetConfig";
import type { TasksNotchConfig, TasksSubTab } from "../../types/tasks";
import type { AiChatNotchConfig, AiChatProviderChoice } from "../../types/aiChat";
import { asNotchPanel, type NotchPanel } from "../types";

export interface UseNotchSettingsOptions {
	windowLabel: string;
	isOverlappedRef: React.MutableRefObject<boolean>;
	triggerEventPeek: (duration?: number) => void;
}

export function useNotchSettings({
	windowLabel,
	isOverlappedRef,
	triggerEventPeek
}: UseNotchSettingsOptions) {
	const triggerEventPeekRef = useRef(triggerEventPeek);
	triggerEventPeekRef.current = triggerEventPeek;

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
	const [lowBatteryThreshold, setLowBatteryThreshold] = useState(() =>
		parseInt(localStorage.getItem("zenith-low-battery-threshold") || "20")
	);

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
	const notchWorkDelayRef = useRef(notchWorkDelay);
	notchWorkDelayRef.current = notchWorkDelay;

	const [notchPosition, setNotchPosition] = useState<NotchPosition>(() => {
		const val = localStorage.getItem("zenith-notch-position");
		return val === "left" || val === "right" ? val : "center";
	});

	const [dockMode, setDockMode] = useState(() => {
		const raw = localStorage.getItem("zenith-dock-mode") || "smart";
		if (raw === "auto-hide") return "smart";
		return raw;
	});
	const [dockEnabled, setDockEnabled] = useState(
		() => localStorage.getItem("zenith-dock-enabled") === "true"
	);

	const [statusWidgets, setStatusWidgets] = useState<WidgetConfig>({
		left: ["weather"],
		right: ["battery"]
	});
	const [showUpdateIndicator, setShowUpdateIndicator] = useState(
		() => localStorage.getItem("zenith-show-update-indicator") !== "false"
	);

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

	const [notificationsEnabled, setNotificationsEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-enabled") !== "false"
	);
	const [notificationsSilent, setNotificationsSilent] = useState(
		() => localStorage.getItem("zenith-notifications-silent") === "true"
	);
	const [notificationsNotchEnabled, setNotificationsNotchEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-notch-enabled") !== "false"
	);

	const toggleNotificationsSetting = useCallback(() => {
		const next = !notificationsEnabled;
		setNotificationsEnabled(next);
		localStorage.setItem("zenith-notifications-enabled", String(next));
		invoke("save_setting", { key: "zenith-notifications-enabled", value: String(next) }).catch(
			console.error
		);
	}, [notificationsEnabled]);

	const toggleNotificationsSilentSetting = useCallback(() => {
		const next = !notificationsSilent;
		setNotificationsSilent(next);
		localStorage.setItem("zenith-notifications-silent", String(next));
		invoke("save_setting", { key: "zenith-notifications-silent", value: String(next) }).catch(
			console.error
		);
	}, [notificationsSilent]);

	const toggleNotificationsNotchSetting = useCallback(() => {
		const next = !notificationsNotchEnabled;
		setNotificationsNotchEnabled(next);
		localStorage.setItem("zenith-notifications-notch-enabled", String(next));
		invoke("save_setting", {
			key: "zenith-notifications-notch-enabled",
			value: String(next)
		}).catch(console.error);
	}, [notificationsNotchEnabled]);

	const [settingsTimerSoundEnabled, setSettingsTimerSoundEnabled] = useState(
		() => localStorage.getItem("zenith-timer-sound-enabled") !== "false"
	);
	const [settingsMusicModeEnabled, setSettingsMusicModeEnabled] = useState(
		() => localStorage.getItem("zenith-music-mode-enabled") !== "false"
	);
	const [rememberPanelEnabled, setRememberPanelEnabled] = useState(
		() =>
			(localStorage.getItem("zenith-notch-remember-panel") ??
				localStorage.getItem("zenith-notch-click-to-open")) !== "false"
	);
	const rememberPanelEnabledRef = useRef(rememberPanelEnabled);
	rememberPanelEnabledRef.current = rememberPanelEnabled;

	const [defaultPanel, setDefaultPanel] = useState<NotchPanel>(
		() => asNotchPanel(localStorage.getItem("zenith-notch-default-panel")) ?? "calendar"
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

	const updateMediaLayout = useCallback((layout: "classic" | "compact") => {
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
	}, []);

	const rememberPanel = useCallback(
		(panel: NotchPanel) => {
			if (panel === lastPanelRef.current) return;
			setLastPanel(panel);
			localStorage.setItem("zenith-notch-last-panel", panel);
			invoke("save_setting", { key: "zenith-notch-last-panel", value: panel }).catch(console.error);
		},
		[]
	);
	const rememberPanelRef = useRef<(panel: NotchPanel) => void>(rememberPanel);
	rememberPanelRef.current = rememberPanel;

	const rememberTasksSubTab = useCallback((tab: TasksSubTab) => {
		setTasksConfig((prev) => ({ ...prev, lastTab: tab }));
		localStorage.setItem("zenith-tasks-last-tab", tab);
		invoke("save_setting", { key: "zenith-tasks-last-tab", value: tab }).catch(() => {});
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

	const [systemSettingsReady, setSystemSettingsReady] = useState(false);
	const [waitForStartupSplash, setWaitForStartupSplash] = useState(false);
	const initialSystemSyncDone = useRef(false);
	const splashDone = useRef(false);
	const systemSyncQueue = useRef<Promise<void>>(Promise.resolve());
	const appliedDock = useRef<{ enabled: boolean; mode: string } | null>(null);
	const appliedNotchMode = useRef<string | null>(null);

	useEffect(() => {
		if (!windowLabel) return;
		let cancelled = false;

		invoke("load_settings")
			.then(async (settings: any) => {
				if (await reloadIfMirrorWasStale(settings)) return;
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
					density:
						getVal("zenith-tasks-density", "comfortable") === "compact" ? "compact" : "comfortable",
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
					(getVal("zenith-notch-remember-panel") ??
						getVal("zenith-notch-click-to-open", "true")) !== "false"
				);
				setDefaultPanel(asNotchPanel(getVal("zenith-notch-default-panel")) ?? "calendar");
				setShelfPersist(getVal("zenith-shelf-persist", "false") === "true");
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
							import("@tauri-apps/plugin-autostart").then(({ enable, isEnabled }) => {
								isEnabled().then((enabled) => {
									if (!enabled) enable().catch(() => {});
								});
							});
						}
						localStorage.setItem("zenith-first-run", "done");
					}
					const rawDockMode = getVal("zenith-dock-mode", "smart") as string;
					const resolvedDockMode = rawDockMode === "auto-hide" ? "smart" : rawDockMode;
					setDockMode(resolvedDockMode);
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
	}, [windowLabel]);

	// Settings sync — consolidated dispatch for all settings events
	useSettingsSync(
		{
			"zenith-weather-enabled": setSettingsWeatherEnabled,
			"zenith-calendar-enabled": setSettingsCalendarEnabled,
			"zenith-prayer-enabled": setSettingsPrayerEnabled,
			"zenith-notifications-enabled": (v: unknown) =>
				setNotificationsEnabled(v !== false && v !== "false"),
			"zenith-notifications-silent": (v: unknown) =>
				setNotificationsSilent(v === true || v === "true"),
			"zenith-notifications-notch-enabled": (v: unknown) =>
				setNotificationsNotchEnabled(v !== false && v !== "false"),
			"zenith-timer-sound-enabled": setSettingsTimerSoundEnabled,
			"zenith-music-mode-enabled": setSettingsMusicModeEnabled,
			"zenith-notch-remember-panel": setRememberPanelEnabled,
			"zenith-notch-default-panel": (v: unknown) => setDefaultPanel(asNotchPanel(v) ?? "calendar"),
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
					Number.isFinite(parsed)
						? String(Math.min(10000, Math.max(500, Math.round(parsed))))
						: "2000"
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
			"zenith-tasks-enabled": (v) =>
				setTasksConfig((prev) => ({ ...prev, enabled: v !== false && v !== "false" })),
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
			"zenith-tasks-show-tasks": (v) =>
				setTasksConfig((prev) => ({ ...prev, showTasksTab: v !== false && v !== "false" })),
			"zenith-tasks-show-notes": (v) =>
				setTasksConfig((prev) => ({ ...prev, showNotesTab: v !== false && v !== "false" })),
			"zenith-tasks-show-completed": (v) =>
				setTasksConfig((prev) => ({ ...prev, showCompleted: v !== false && v !== "false" })),
			"zenith-tasks-show-task-notes": (v) =>
				setTasksConfig((prev) => ({ ...prev, showTaskNotes: v !== false && v !== "false" })),
			"zenith-tasks-show-source-badge": (v) =>
				setTasksConfig((prev) => ({ ...prev, showSourceBadge: v !== false && v !== "false" })),
			"zenith-tasks-show-quick-add": (v) =>
				setTasksConfig((prev) => ({ ...prev, showQuickAdd: v !== false && v !== "false" })),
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
			"zenith-tasks-auto-sync": (v) =>
				setTasksConfig((prev) => ({ ...prev, autoSync: v !== false && v !== "false" })),
			"zenith-tasks-sync-interval": (v) =>
				setTasksConfig((prev) => ({ ...prev, syncIntervalSec: Number(v) || 120 })),
			"zenith-ai-chat-enabled": (v) =>
				setAiChatConfig((prev) => ({ ...prev, enabled: v !== false && v !== "false" })),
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
					sharedProvider: v === "groq" || v === "openai" || v === "custom" ? v : "gemini"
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
						if (appliedNotchMode.current !== notchMode) {
							await invoke("change_notch_mode", { mode: notchMode });
							appliedNotchMode.current = notchMode;
						}
						if (cancelled) return;
						await invoke("sync_appbar");
						if (cancelled) return;
						const wasInitialSync = !initialSystemSyncDone.current;
						initialSystemSyncDone.current = true;
						if (wasInitialSync) {
							if (
								notchMode === "peek" ||
								notchMode === "smart" ||
								(notchMode === "work" &&
									!(notchWorkDelayRef.current === "never" && isOverlappedRef.current))
							) {
								triggerEventPeekRef.current(4000);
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
	}, [windowLabel, systemSettingsReady, waitForStartupSplash, dockEnabled, dockMode, notchMode]);

	return {
		scale,
		timeFormat24h,
		lowBatteryThreshold,
		notchMode,
		notchWorkDelay,
		notchPosition,
		dockMode,
		statusWidgets,
		showUpdateIndicator,
		settingsWeatherEnabled,
		settingsCalendarEnabled,
		settingsPrayerEnabled,
		tasksConfig,
		aiChatConfig,
		aiChatEnabledRef,
		notificationsEnabled,
		notificationsSilent,
		notificationsNotchEnabled,
		toggleNotificationsSetting,
		toggleNotificationsSilentSetting,
		toggleNotificationsNotchSetting,
		settingsTimerSoundEnabled,
		settingsMusicModeEnabled,
		rememberPanelEnabled,
		rememberPanelEnabledRef,
		defaultPanel,
		lastPanel,
		lastPanelRef,
		rememberPanel,
		rememberPanelRef,
		settingsMusicCompactNotch,
		shelfPersist,
		settingsVisualizerEnabled,
		settingsAlbumArtEnabled,
		settingsAmbienceEnabled,
		settingsCompactGlowEnabled,
		settingsCornersEnabled,
		notchFloating,
		mediaLayout,
		updateMediaLayout,
		rememberTasksSubTab,
		toggleDockModeSetting,
		toggleNotchModeSetting
	};
}
