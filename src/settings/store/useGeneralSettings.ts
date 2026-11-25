import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getVersion } from "@tauri-apps/api/app";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import type { UpdateCheckResult } from "../../updater";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useGeneralSettings(persistence: Pick<SettingPersistence, "saveSetting">) {
	const { saveSetting } = persistence;

	const [autostart, setAutostart] = useState(false);
	const [showUpdateIndicator, setShowUpdateIndicator] = useState(
		() => localStorage.getItem("zenith-show-update-indicator") !== "false"
	);
	const [timeFormat24h, setTimeFormat24h] = useState(
		() => localStorage.getItem("zenith-time-format-24h") === "true"
	);
	const [lowBatteryThreshold, setLowBatteryThreshold] = useState(20);
	const [updateStatus, setUpdateStatus] = useState<
		"idle" | "checking" | "available" | "uptodate" | "error" | "downloading" | "installing"
	>("idle");
	const [updateVersion, setUpdateVersion] = useState("");
	const [appVersion, setAppVersion] = useState("");
	const [autoUpdate, setAutoUpdate] = useState(
		() => localStorage.getItem("zenith-auto-update") === "true"
	);

	const checkForUpdates = useCallback(async (manual = true) => {
		setUpdateStatus("checking");
		try {
			const result = await invoke<UpdateCheckResult>("check_for_updates", { force: manual });
			if (result.available) {
				setUpdateStatus("available");
				setUpdateVersion(result.version ?? "");
			} else {
				setUpdateStatus("uptodate");
			}
		} catch (e) {
			console.error("Updater error:", e);
			setUpdateStatus("error");
		}
	}, []);

	const installUpdate = useCallback(async () => {
		try {
			setUpdateStatus("downloading");
			await invoke("install_update");
			setUpdateStatus("idle");
		} catch (e) {
			console.error(e);
			setUpdateStatus("error");
		}
	}, []);

	useEffect(() => {
		let disposed = false;
		isEnabled()
			.then((enabled) => {
				if (!disposed) setAutostart(enabled);
			})
			.catch(() => {});

		getVersion()
			.then((ver) => {
				if (!disposed) setAppVersion(ver || "3.1.2");
			})
			.catch(() => {
				if (!disposed) setAppVersion("3.1.2");
			});

		void checkForUpdates(false);
		return () => {
			disposed = true;
		};
	}, [checkForUpdates]);

	useEffect(() => {
		let disposed = false;
		let unlisten: (() => void) | undefined;

		listen<{ status: string; progress?: number }>("auto-update-status", (event) => {
			if (disposed) return;
			switch (event.payload.status) {
				case "downloading":
					setUpdateStatus("downloading");
					break;
				case "installing":
					setUpdateStatus("installing");
					break;
				case "done":
					setUpdateStatus((prev) =>
						prev === "downloading" || prev === "installing" ? "idle" : prev
					);
					break;
			}
		})
			.then((fn) => {
				if (disposed) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlisten?.();
		};
	}, []);

	const toggleAutostart = async () => {
		try {
			const currentlyEnabled = await isEnabled();
			if (currentlyEnabled) {
				await disable();
				setAutostart(false);
			} else {
				await enable();
				setAutostart(true);
			}
		} catch {}
	};

	const toggleUpdateIndicator = () => {
		const next = !showUpdateIndicator;
		setShowUpdateIndicator(next);
		saveSetting("zenith-show-update-indicator", String(next));
	};

	const toggleTimeFormat24h = () => {
		const next = !timeFormat24h;
		setTimeFormat24h(next);
		saveSetting("zenith-time-format-24h", String(next));
	};

	const toggleAutoUpdate = () => {
		const next = !autoUpdate;
		setAutoUpdate(next);
		saveSetting("zenith-auto-update", String(next));
	};

	const handleThresholdChange = (val: number) => {
		setLowBatteryThreshold(val);
		saveSetting("zenith-low-battery-threshold", val.toString());
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-time-format-24h"), setTimeFormat24h, readBool);
		applySetting(getVal("zenith-show-update-indicator"), setShowUpdateIndicator, readBool);
		applySetting(getVal("zenith-auto-update"), setAutoUpdate, readBool);
		applySetting(getVal("zenith-low-battery-threshold"), setLowBatteryThreshold, parseInt);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-show-update-indicator": setShowUpdateIndicator,
		"zenith-time-format-24h": setTimeFormat24h,
		"zenith-low-battery-threshold": setLowBatteryThreshold,
		"zenith-auto-update": setAutoUpdate
	};

	return {
		autostart,
		toggleAutostart,
		autoUpdate,
		toggleAutoUpdate,
		lowBatteryThreshold,
		handleThresholdChange,
		timeFormat24h,
		toggleTimeFormat24h,
		showUpdateIndicator,
		toggleUpdateIndicator,
		updateStatus,
		updateVersion,
		appVersion,
		checkForUpdates,
		installUpdate,
		applyLoaded,
		syncHandlers
	};
}
