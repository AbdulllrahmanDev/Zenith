import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import type { UpdateCheckResult } from "../../updater";
import type { BatteryDetails } from "../../batteryTooltip";
import type { WidgetConfig } from "../../components/StatusWidgetConfig";
import { useTrailingThrottle } from "../../hooks/useTrailingThrottle";
import type { NotchPanelMode, WifiStatus } from "../types";

export interface UseSystemTelemetryOptions {
	windowLabel: string;
	isNativeVisible: boolean;
	isVisible: boolean;
	isHidden: boolean;
	isReady: boolean;
	isOpen: boolean;
	notchPanelMode: NotchPanelMode;
	notchMode: string;
	timeFormat24h: boolean;
	lowBatteryThreshold: number;
	statusWidgets: WidgetConfig;
	triggerEventPeek: (duration?: number) => void;
}

export function useSystemTelemetry({
	windowLabel,
	isNativeVisible,
	isVisible,
	isHidden,
	isReady,
	isOpen,
	notchPanelMode,
	notchMode,
	timeFormat24h,
	lowBatteryThreshold,
	statusWidgets,
	triggerEventPeek
}: UseSystemTelemetryOptions) {
	const [time, setTime] = useState("");
	const [batteryLevel, setBatteryLevel] = useState(100);
	const [isCharging, setIsCharging] = useState(false);
	const [batteryDetails, setBatteryDetails] = useState<BatteryDetails | null>(null);
	const [showPowerPulse, setShowPowerPulse] = useState(false);
	const [showLowBatteryPulse, setShowLowBatteryPulse] = useState(false);
	const prevChargingRef = useRef<boolean | null>(null);
	const powerPulseTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const lowBatteryPulseTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const lowBatteryPulseShownRef = useRef<boolean>(false);

	const [updateAvailable, setUpdateAvailable] = useState(false);
	const [showUpdatePulse, setShowUpdatePulse] = useState(false);
	const updatePulseTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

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
	const [btConnectedNames, setBtConnectedNames] = useState<string[]>([]);
	const [batterySaverEnabled, setBatterySaverEnabled] = useState(false);
	const [currentBrightness, setCurrentBrightness] = useState(50);

	// System metrics for status widgets
	const [cpuUsage, setCpuUsage] = useState(0);
	const [ramUsage, setRamUsage] = useState(0);
	const [diskSpace, setDiskSpace] = useState(0);
	const [netUpSpeed, setNetUpSpeed] = useState(0);
	const [netDownSpeed, setNetDownSpeed] = useState(0);

	// Cleanup pulse timers on unmount
	useEffect(() => {
		return () => {
			if (powerPulseTimeoutRef.current) clearTimeout(powerPulseTimeoutRef.current);
			if (lowBatteryPulseTimeoutRef.current) clearTimeout(lowBatteryPulseTimeoutRef.current);
		};
	}, []);

	// Power change pulse
	useEffect(() => {
		if (isReady && prevChargingRef.current !== null && prevChargingRef.current !== isCharging) {
			setShowPowerPulse(true);
			if (notchMode === "peek") triggerEventPeek(4000);
			if (powerPulseTimeoutRef.current) clearTimeout(powerPulseTimeoutRef.current);
			powerPulseTimeoutRef.current = setTimeout(() => {
				setShowPowerPulse(false);
			}, 4000);
		}
		prevChargingRef.current = isCharging;
	}, [isCharging, isReady, notchMode, triggerEventPeek]);

	// Low battery pulse
	useEffect(() => {
		if (
			isReady &&
			batteryLevel <= lowBatteryThreshold &&
			!isCharging &&
			!lowBatteryPulseShownRef.current
		) {
			setShowLowBatteryPulse(true);
			if (notchMode === "peek") triggerEventPeek(5000);
			lowBatteryPulseShownRef.current = true;
			if (lowBatteryPulseTimeoutRef.current) clearTimeout(lowBatteryPulseTimeoutRef.current);
			lowBatteryPulseTimeoutRef.current = setTimeout(() => setShowLowBatteryPulse(false), 5000);
		}

		if (isCharging || batteryLevel > lowBatteryThreshold) {
			lowBatteryPulseShownRef.current = false;
		}
	}, [batteryLevel, isCharging, lowBatteryThreshold, isReady, notchMode, triggerEventPeek]);

	// Update state listener (main window only)
	useEffect(() => {
		if (windowLabel !== "main") return;

		let unlisten: (() => void) | undefined;
		let disposed = false;

		listen<UpdateCheckResult>("update-available", (event) => {
			if (disposed) return;
			setUpdateAvailable(event.payload.available);
			if (!event.payload.available) {
				setShowUpdatePulse(false);
				if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
				return;
			}
			setShowUpdatePulse(true);
			if (notchMode === "peek") triggerEventPeek(6000);
			if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
			updatePulseTimerRef.current = setTimeout(() => {
				setShowUpdatePulse(false);
			}, 6000);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		invoke<UpdateCheckResult>("get_update_state")
			.then((state) => {
				if (!disposed && state.available) setUpdateAvailable(true);
			})
			.catch((e) => console.error("Failed to read update state:", e));

		return () => {
			disposed = true;
			unlisten?.();
			if (updatePulseTimerRef.current) clearTimeout(updatePulseTimerRef.current);
		};
	}, [windowLabel, notchMode, triggerEventPeek]);

	// Clock update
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
		let disposed = false;
		let battery: any = null;
		let updateBattery: (() => void) | null = null;

		const initBattery = async () => {
			try {
				const b = await (navigator as any).getBattery();
				if (disposed || !b) return;
				battery = b;

				updateBattery = () => {
					setBatteryLevel(Math.round(b.level * 100));
					setIsCharging(b.charging);
				};

				updateBattery();
				b.addEventListener("levelchange", updateBattery);
				b.addEventListener("chargingchange", updateBattery);
			} catch {
				// Battery API not supported
			}
		};

		void initBattery();

		return () => {
			disposed = true;
			if (battery && updateBattery) {
				battery.removeEventListener("levelchange", updateBattery);
				battery.removeEventListener("chargingchange", updateBattery);
			}
		};
	}, []);

	// Listen for Volume Changes (with disposed guard)
	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;
		listen<{ volume: number; is_muted: boolean }>("volume-change", (event) => {
			if (disposed) return;
			setVolume(event.payload.volume);
			setIsMuted(event.payload.is_muted);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlistenFn?.();
		};
	}, []);

	const refreshWifiStatus = useCallback(async (): Promise<boolean> => {
		try {
			setWifiStatus(await invoke<WifiStatus>("get_wifi_status"));
			return true;
		} catch {
			return false;
		}
	}, []);

	// Seed the Wi-Fi pill at startup with bounded retries.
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

	// Connected Bluetooth devices for the tile
	useEffect(() => {
		if (!bluetoothEnabled) {
			setBtConnectedNames([]);
			return;
		}
		let disposed = false;
		let unlistenFn: (() => void) | undefined;
		const refresh = () =>
			invoke<{ name: string; connected: boolean }[]>("bluetooth_list_devices")
				.then((devices) => {
					if (!disposed) {
						setBtConnectedNames(devices.filter((d) => d.connected).map((d) => d.name));
					}
				})
				.catch(() => {});
		let debounce: ReturnType<typeof setTimeout> | undefined;
		void refresh();
		listen("bluetooth-changed", () => {
			if (disposed) return;
			clearTimeout(debounce);
			debounce = setTimeout(() => void refresh(), 400);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			clearTimeout(debounce);
			unlistenFn?.();
		};
	}, [bluetoothEnabled]);

	// Wi-Fi changed event listener (with disposed guard)
	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;
		let debounce: ReturnType<typeof setTimeout> | undefined;
		listen("wifi-changed", () => {
			if (disposed) return;
			clearTimeout(debounce);
			debounce = setTimeout(() => void refreshWifiStatus(), 300);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			clearTimeout(debounce);
			unlistenFn?.();
		};
	}, [refreshWifiStatus]);

	// Load bluetooth/volume/brightness state when window becomes natively visible
	useEffect(() => {
		if (!isNativeVisible) return;
		invoke<boolean>("get_bluetooth_state")
			.then(setBluetoothEnabled)
			.catch(() => {});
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
	}, [isNativeVisible]);

	const hasCpuWidget = statusWidgets.left.includes("cpu") || statusWidgets.right.includes("cpu");
	const hasRamWidget = statusWidgets.left.includes("ram") || statusWidgets.right.includes("ram");
	const hasDiskWidget = statusWidgets.left.includes("disk") || statusWidgets.right.includes("disk");
	const hasNetWidget = statusWidgets.left.includes("net") || statusWidgets.right.includes("net");
	const hasBatteryWidget =
		statusWidgets.left.includes("battery") || statusWidgets.right.includes("battery");
	const telemetryWindowActive = isNativeVisible && isVisible && !isHidden;

	// Poll battery saver state every 5s only when visible and the battery widget or command center uses it
	useEffect(() => {
		const needsBatterySaver =
			telemetryWindowActive &&
			(hasBatteryWidget || (isOpen && notchPanelMode === "command-center"));
		if (!needsBatterySaver) return;
		const refreshBatterySaver = () => {
			invoke<boolean>("get_battery_saver_state")
				.then(setBatterySaverEnabled)
				.catch(() => {});
		};
		refreshBatterySaver();
		const interval = setInterval(refreshBatterySaver, 5000);
		return () => clearInterval(interval);
	}, [telemetryWindowActive, hasBatteryWidget, isOpen, notchPanelMode]);

	// Refresh Wi-Fi status while the command center is open
	useEffect(() => {
		if (!telemetryWindowActive || notchPanelMode !== "command-center") return;
		void refreshWifiStatus();
		const interval = setInterval(() => void refreshWifiStatus(), 5000);
		return () => clearInterval(interval);
	}, [telemetryWindowActive, notchPanelMode, refreshWifiStatus]);

	// Poll system metrics only for enabled status widgets while this notch window is active
	useEffect(() => {
		const anyMetricEnabled = hasCpuWidget || hasRamWidget || hasDiskWidget || hasNetWidget;
		if (!telemetryWindowActive || !anyMetricEnabled) return;

		const fetchMetrics = () => {
			if (hasCpuWidget) {
				invoke<number>("get_cpu_usage")
					.then(setCpuUsage)
					.catch((e) => console.warn("CPU:", e));
			}
			if (hasRamWidget) {
				invoke<number>("get_ram_usage")
					.then(setRamUsage)
					.catch((e) => console.warn("RAM:", e));
			}
			if (hasDiskWidget) {
				invoke<number>("get_disk_space")
					.then(setDiskSpace)
					.catch((e) => console.warn("Disk:", e));
			}
			if (hasNetWidget) {
				invoke<[number, number]>("get_network_speed")
					.then(([up, down]) => {
						setNetUpSpeed(up);
						setNetDownSpeed(down);
					})
					.catch(() => {});
			}
		};
		fetchMetrics();
		const interval = setInterval(fetchMetrics, 3000);
		return () => clearInterval(interval);
	}, [telemetryWindowActive, hasCpuWidget, hasRamWidget, hasDiskWidget, hasNetWidget]);

	// Listen for brightness changes (with disposed guard)
	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;
		listen<{ brightness: number }>("brightness-change", (event) => {
			if (!disposed) setCurrentBrightness(event.payload.brightness);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});
		return () => {
			disposed = true;
			unlistenFn?.();
		};
	}, []);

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

	const toggleBluetooth = useCallback(async () => {
		const newState = !bluetoothEnabled;
		setBluetoothEnabled(newState);
		try {
			await invoke("set_bluetooth_state", { enabled: newState });
		} catch (e) {
			setBluetoothEnabled(!newState);
			console.error("Failed to toggle Bluetooth:", e);
		}
	}, [bluetoothEnabled]);

	const refreshBatteryDetails = useCallback(() => {
		invoke<BatteryDetails>("get_battery_details")
			.then(setBatteryDetails)
			.catch((err) => console.error("Failed to read battery details:", err));
	}, []);

	const openBatterySaverSettings = useCallback(async () => {
		try {
			await invoke("open_battery_saver_settings");
		} catch (e) {
			console.error("Failed to open Battery Saver settings:", e);
		}
	}, []);

	return {
		time,
		batteryLevel,
		isCharging,
		batteryDetails,
		refreshBatteryDetails,
		showPowerPulse,
		showLowBatteryPulse,
		updateAvailable,
		showUpdatePulse,
		displayVolume,
		handleVolumeChange,
		wifiStatus,
		wifiEnabled,
		wifiConnected,
		toggleWifi,
		bluetoothEnabled,
		btConnectedNames,
		toggleBluetooth,
		batterySaverEnabled,
		openBatterySaverSettings,
		currentBrightness,
		handleBrightnessChange,
		cpuUsage,
		ramUsage,
		diskSpace,
		netUpSpeed,
		netDownSpeed
	};
}
