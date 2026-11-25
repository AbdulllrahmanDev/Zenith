import { useCallback, useState } from "react";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useOverlaySettingsState(persistence: Pick<SettingPersistence, "saveSetting">) {
	const { saveSetting } = persistence;

	const [volumeOverlayEnabled, setVolumeOverlayEnabled] = useState(true);
	const [volumeEdgeEnabled, setVolumeEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-volume-edge-enabled") !== "false"
	);
	const [brightnessOverlayEnabled, setBrightnessOverlayEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-overlay-enabled") !== "false"
	);
	const [brightnessEdgeEnabled, setBrightnessEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-edge-enabled") !== "false"
	);

	const toggleVolumeOverlay = () => {
		const next = !volumeOverlayEnabled;
		setVolumeOverlayEnabled(next);
		saveSetting("zenith-volume-overlay-enabled", String(next));
	};

	const toggleVolumeEdge = () => {
		const next = !volumeEdgeEnabled;
		setVolumeEdgeEnabled(next);
		saveSetting("zenith-volume-edge-enabled", String(next));
	};

	const toggleBrightnessOverlay = () => {
		const next = !brightnessOverlayEnabled;
		setBrightnessOverlayEnabled(next);
		saveSetting("zenith-brightness-overlay-enabled", String(next));
	};

	const toggleBrightnessEdge = () => {
		const next = !brightnessEdgeEnabled;
		setBrightnessEdgeEnabled(next);
		saveSetting("zenith-brightness-edge-enabled", String(next));
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-volume-overlay-enabled"), setVolumeOverlayEnabled, readBool);
		applySetting(getVal("zenith-brightness-overlay-enabled"), setBrightnessOverlayEnabled, readBool);
		applySetting(getVal("zenith-volume-edge-enabled"), setVolumeEdgeEnabled, readBool);
		applySetting(getVal("zenith-brightness-edge-enabled"), setBrightnessEdgeEnabled, readBool);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-volume-overlay-enabled": setVolumeOverlayEnabled,
		"zenith-volume-edge-enabled": setVolumeEdgeEnabled,
		"zenith-brightness-overlay-enabled": setBrightnessOverlayEnabled,
		"zenith-brightness-edge-enabled": setBrightnessEdgeEnabled
	};

	return {
		volumeOverlayEnabled,
		toggleVolumeOverlay,
		volumeEdgeEnabled,
		toggleVolumeEdge,
		brightnessOverlayEnabled,
		toggleBrightnessOverlay,
		brightnessEdgeEnabled,
		toggleBrightnessEdge,
		applyLoaded,
		syncHandlers
	};
}
