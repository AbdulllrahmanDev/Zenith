import { useCallback, useState } from "react";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useMouseSettingsState(
	persistence: Pick<SettingPersistence, "saveSetting" | "saveSettingDebounced">
) {
	const { saveSetting, saveSettingDebounced } = persistence;

	const [mouseRadialEnabled, setMouseRadialEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-radial-enabled") !== "false"
	);
	const [mouseTriggerButton, setMouseTriggerButton] = useState(
		() => localStorage.getItem("zenith-mouse-trigger-button") || "middle"
	);
	const [mouseTriggerMode, setMouseTriggerMode] = useState<"hold" | "click">(
		() => (localStorage.getItem("zenith-mouse-trigger-mode") === "click" ? "click" : "hold")
	);
	const [mousePlacement, setMousePlacement] = useState<"cursor" | "center">(
		() => (localStorage.getItem("zenith-mouse-placement") === "center" ? "center" : "cursor")
	);
	const [mouseMonitor, setMouseMonitor] = useState<"cursor" | "primary">(
		() => (localStorage.getItem("zenith-mouse-monitor") === "primary" ? "primary" : "cursor")
	);
	const [mouseSelectionMode, setMouseSelectionMode] = useState<"area" | "cursor">(
		() => (localStorage.getItem("zenith-mouse-selection-mode") === "cursor" ? "cursor" : "area")
	);
	const [mouseAreaWedges, setMouseAreaWedges] = useState(
		() => localStorage.getItem("zenith-mouse-area-wedges") !== "false"
	);
	const [mouseInstantActivate, setMouseInstantActivate] = useState<"off" | "dwell">(
		() => (localStorage.getItem("zenith-mouse-instant-activate") === "dwell" ? "dwell" : "off")
	);
	const [mouseInstantDwellMs, setMouseInstantDwellMs] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-instant-dwell-ms") || "220", 10)
	);
	const [mouseInstantSensitivity, setMouseInstantSensitivity] = useState<"low" | "medium" | "high">(
		() => {
			const s = localStorage.getItem("zenith-mouse-instant-sensitivity");
			return s === "low" || s === "high" ? s : "medium";
		}
	);
	const [mouseNumberLaunch, setMouseNumberLaunch] = useState(
		() => localStorage.getItem("zenith-mouse-number-launch") !== "false"
	);
	const [mouseNumberLabels, setMouseNumberLabels] = useState(
		() => localStorage.getItem("zenith-mouse-number-labels") !== "false"
	);
	const [mouseWorkspacePeek, setMouseWorkspacePeek] = useState(
		() => localStorage.getItem("zenith-mouse-workspace-peek") !== "false"
	);
	const [mouseWorkspacePeekStyle, setMouseWorkspacePeekStyle] = useState<"fan" | "ring">(
		() => (localStorage.getItem("zenith-mouse-workspace-peek-style") === "ring" ? "ring" : "fan")
	);
	const [mouseWorkspacePeekDelayMs, setMouseWorkspacePeekDelayMs] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-workspace-peek-delay-ms") || "220", 10)
	);
	const [mouseGameModeEnabled, setMouseGameModeEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-game-mode-enabled") !== "false"
	);
	const [mouseGameModeScope, setMouseGameModeScope] = useState<"all" | "list">(
		() => (localStorage.getItem("zenith-mouse-game-mode-scope") === "list" ? "list" : "all")
	);
	const [mouseGameModeBlockedApps, setMouseGameModeBlockedApps] = useState(
		() =>
			localStorage.getItem("zenith-mouse-game-mode-blocked-apps") ||
			"csgo.exe, valorant.exe, league of legends.exe, dota2.exe"
	);
	const [mouseGameModeAutoDetect, setMouseGameModeAutoDetect] = useState(
		() => localStorage.getItem("zenith-mouse-game-mode-auto-detect") !== "false"
	);
	const [mouseSoundEnabled, setMouseSoundEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-sound-enabled") !== "false"
	);
	const [mouseSoundVolume, setMouseSoundVolume] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-sound-volume") || "70", 10)
	);
	const [mouseMenuRadius, setMouseMenuRadius] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-menu-radius") || "126", 10)
	);
	const [mouseIconSize, setMouseIconSize] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-icon-size") || "56", 10)
	);
	const [mouseAppSpacing, setMouseAppSpacing] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-app-spacing") || "12", 10)
	);
	const [mouseBackdropOpacity, setMouseBackdropOpacity] = useState<number>(
		() => parseFloat(localStorage.getItem("zenith-mouse-backdrop-opacity") || "0.75")
	);
	const [mouseHoverColor, setMouseHoverColor] = useState<string>(
		() => localStorage.getItem("zenith-mouse-hover-color") || "#FFFFFF"
	);
	const [mouseActivationThreshold, setMouseActivationThreshold] = useState<number>(
		() => parseInt(localStorage.getItem("zenith-mouse-activation-threshold") || "60", 10)
	);
	const [mouseShowLabels, setMouseShowLabels] = useState<boolean>(
		() => localStorage.getItem("zenith-mouse-show-labels") !== "false"
	);
	const [mouseAlwaysShowLabels, setMouseAlwaysShowLabels] = useState<boolean>(
		() => localStorage.getItem("zenith-mouse-always-show-labels") === "true"
	);
	const [mouseShowWorkspacePill, setMouseShowWorkspacePill] = useState<boolean>(
		() => localStorage.getItem("zenith-mouse-show-workspace-pill") !== "false"
	);
	const [mouseOpenSound, setMouseOpenSound] = useState<string>(
		() => localStorage.getItem("zenith-mouse-open-sound") || "sub-tick"
	);
	const [mouseHoverSound, setMouseHoverSound] = useState<string>(
		() => localStorage.getItem("zenith-mouse-hover-sound") || "sub-tick"
	);

	const toggleMouseRadial = () => {
		const next = !mouseRadialEnabled;
		setMouseRadialEnabled(next);
		saveSetting("zenith-mouse-radial-enabled", String(next));
	};

	const handleMouseTriggerButtonChange = useCallback(
		(btn: string) => {
			setMouseTriggerButton(btn);
			saveSetting("zenith-mouse-trigger-button", btn);
		},
		[saveSetting]
	);

	const handleMouseTriggerModeChange = (mode: "hold" | "click") => {
		setMouseTriggerMode(mode);
		saveSetting("zenith-mouse-trigger-mode", mode);
	};

	const handleMousePlacementChange = (placement: "cursor" | "center") => {
		setMousePlacement(placement);
		saveSetting("zenith-mouse-placement", placement);
	};

	const handleMouseMonitorChange = (monitor: "cursor" | "primary") => {
		setMouseMonitor(monitor);
		saveSetting("zenith-mouse-monitor", monitor);
	};

	const handleMouseSelectionModeChange = (mode: "area" | "cursor") => {
		setMouseSelectionMode(mode);
		saveSetting("zenith-mouse-selection-mode", mode);
	};

	const toggleMouseAreaWedges = () => {
		const next = !mouseAreaWedges;
		setMouseAreaWedges(next);
		saveSetting("zenith-mouse-area-wedges", String(next));
	};

	const handleMouseInstantActivateChange = (val: "off" | "dwell") => {
		setMouseInstantActivate(val);
		saveSetting("zenith-mouse-instant-activate", val);
	};

	const handleMouseInstantDwellMsChange = (val: number) => {
		setMouseInstantDwellMs(val);
		saveSettingDebounced("zenith-mouse-instant-dwell-ms", String(val));
	};

	const handleMouseInstantSensitivityChange = (val: "low" | "medium" | "high") => {
		setMouseInstantSensitivity(val);
		saveSetting("zenith-mouse-instant-sensitivity", val);
	};

	const toggleMouseNumberLaunch = () => {
		const next = !mouseNumberLaunch;
		setMouseNumberLaunch(next);
		saveSetting("zenith-mouse-number-launch", String(next));
	};

	const toggleMouseNumberLabels = () => {
		const next = !mouseNumberLabels;
		setMouseNumberLabels(next);
		saveSetting("zenith-mouse-number-labels", String(next));
	};

	const toggleMouseWorkspacePeek = () => {
		const next = !mouseWorkspacePeek;
		setMouseWorkspacePeek(next);
		saveSetting("zenith-mouse-workspace-peek", String(next));
	};

	const handleMouseWorkspacePeekStyleChange = (style: "fan" | "ring") => {
		setMouseWorkspacePeekStyle(style);
		saveSetting("zenith-mouse-workspace-peek-style", style);
	};

	const handleMouseWorkspacePeekDelayMsChange = (val: number) => {
		setMouseWorkspacePeekDelayMs(val);
		saveSettingDebounced("zenith-mouse-workspace-peek-delay-ms", String(val));
	};

	const toggleMouseGameMode = () => {
		const next = !mouseGameModeEnabled;
		setMouseGameModeEnabled(next);
		saveSetting("zenith-mouse-game-mode-enabled", String(next));
	};

	const handleMouseGameModeScopeChange = (scope: "all" | "list") => {
		setMouseGameModeScope(scope);
		saveSetting("zenith-mouse-game-mode-scope", scope);
	};

	const handleMouseGameModeBlockedAppsChange = (apps: string) => {
		setMouseGameModeBlockedApps(apps);
		saveSetting("zenith-mouse-game-mode-blocked-apps", apps);
	};

	const toggleMouseGameModeAutoDetect = () => {
		const next = !mouseGameModeAutoDetect;
		setMouseGameModeAutoDetect(next);
		saveSetting("zenith-mouse-game-mode-auto-detect", String(next));
	};

	const toggleMouseSound = () => {
		const next = !mouseSoundEnabled;
		setMouseSoundEnabled(next);
		saveSetting("zenith-mouse-sound-enabled", String(next));
	};

	const handleMouseSoundVolumeChange = (val: number) => {
		setMouseSoundVolume(val);
		saveSettingDebounced("zenith-mouse-sound-volume", String(val));
	};

	const handleMouseMenuRadiusChange = (val: number) => {
		setMouseMenuRadius(val);
		saveSettingDebounced("zenith-mouse-menu-radius", String(val));
	};

	const handleMouseIconSizeChange = (val: number) => {
		setMouseIconSize(val);
		saveSettingDebounced("zenith-mouse-icon-size", String(val));
	};

	const handleMouseAppSpacingChange = (val: number) => {
		setMouseAppSpacing(val);
		saveSettingDebounced("zenith-mouse-app-spacing", String(val));
	};

	const handleMouseBackdropOpacityChange = (val: number) => {
		setMouseBackdropOpacity(val);
		saveSettingDebounced("zenith-mouse-backdrop-opacity", String(val));
	};

	const handleMouseHoverColorChange = (val: string) => {
		setMouseHoverColor(val);
		saveSettingDebounced("zenith-mouse-hover-color", val);
	};

	const handleMouseActivationThresholdChange = (val: number) => {
		setMouseActivationThreshold(val);
		saveSettingDebounced("zenith-mouse-activation-threshold", String(val));
	};

	const toggleMouseShowLabels = () => {
		const next = !mouseShowLabels;
		setMouseShowLabels(next);
		saveSetting("zenith-mouse-show-labels", String(next));
	};

	const toggleMouseAlwaysShowLabels = () => {
		const next = !mouseAlwaysShowLabels;
		setMouseAlwaysShowLabels(next);
		saveSetting("zenith-mouse-always-show-labels", String(next));
	};

	const toggleMouseShowWorkspacePill = () => {
		const next = !mouseShowWorkspacePill;
		setMouseShowWorkspacePill(next);
		saveSetting("zenith-mouse-show-workspace-pill", String(next));
	};

	const handleMouseOpenSoundChange = (val: string) => {
		setMouseOpenSound(val);
		saveSetting("zenith-mouse-open-sound", val);
	};

	const handleMouseHoverSoundChange = (val: string) => {
		setMouseHoverSound(val);
		saveSetting("zenith-mouse-hover-sound", val);
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-mouse-radial-enabled"), setMouseRadialEnabled, readBool);
		applySetting(getVal("zenith-mouse-trigger-button"), setMouseTriggerButton, (v) => v);
		applySetting(getVal("zenith-mouse-trigger-mode"), setMouseTriggerMode, (v) =>
			v === "click" ? "click" : "hold"
		);
		applySetting(getVal("zenith-mouse-placement"), setMousePlacement, (v) =>
			v === "center" ? "center" : "cursor"
		);
		applySetting(getVal("zenith-mouse-monitor"), setMouseMonitor, (v) =>
			v === "primary" ? "primary" : "cursor"
		);
		applySetting(getVal("zenith-mouse-selection-mode"), setMouseSelectionMode, (v) =>
			v === "cursor" ? "cursor" : "area"
		);
		applySetting(getVal("zenith-mouse-area-wedges"), setMouseAreaWedges, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-instant-activate"), setMouseInstantActivate, (v) =>
			v === "dwell" ? "dwell" : "off"
		);
		applySetting(getVal("zenith-mouse-instant-dwell-ms"), setMouseInstantDwellMs, parseInt);
		applySetting(getVal("zenith-mouse-instant-sensitivity"), setMouseInstantSensitivity, (v) =>
			v === "low" || v === "high" ? v : "medium"
		);
		applySetting(getVal("zenith-mouse-number-launch"), setMouseNumberLaunch, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-number-labels"), setMouseNumberLabels, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-workspace-peek"), setMouseWorkspacePeek, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-workspace-peek-style"), setMouseWorkspacePeekStyle, (v) =>
			v === "ring" ? "ring" : "fan"
		);
		applySetting(getVal("zenith-mouse-workspace-peek-delay-ms"), setMouseWorkspacePeekDelayMs, parseInt);
		applySetting(
			getVal("zenith-mouse-game-mode-enabled"),
			setMouseGameModeEnabled,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-mouse-game-mode-scope"), setMouseGameModeScope, (v) =>
			v === "list" ? "list" : "all"
		);
		applySetting(getVal("zenith-mouse-game-mode-blocked-apps"), setMouseGameModeBlockedApps, (v) => v);
		applySetting(
			getVal("zenith-mouse-game-mode-auto-detect"),
			setMouseGameModeAutoDetect,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-mouse-sound-enabled"), setMouseSoundEnabled, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-sound-volume"), setMouseSoundVolume, parseInt);
		applySetting(getVal("zenith-mouse-menu-radius"), setMouseMenuRadius, parseInt);
		applySetting(getVal("zenith-mouse-icon-size"), setMouseIconSize, parseInt);
		applySetting(getVal("zenith-mouse-app-spacing"), setMouseAppSpacing, parseInt);
		applySetting(getVal("zenith-mouse-backdrop-opacity"), setMouseBackdropOpacity, parseFloat);
		applySetting(getVal("zenith-mouse-hover-color"), setMouseHoverColor, (v) => v);
		applySetting(getVal("zenith-mouse-activation-threshold"), setMouseActivationThreshold, parseInt);
		applySetting(getVal("zenith-mouse-show-labels"), setMouseShowLabels, (v) => v !== "false");
		applySetting(getVal("zenith-mouse-always-show-labels"), setMouseAlwaysShowLabels, readBool);
		applySetting(
			getVal("zenith-mouse-show-workspace-pill"),
			setMouseShowWorkspacePill,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-mouse-open-sound"), setMouseOpenSound, (v) => v);
		applySetting(getVal("zenith-mouse-hover-sound"), setMouseHoverSound, (v) => v);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-mouse-radial-enabled": setMouseRadialEnabled,
		"zenith-mouse-trigger-button": setMouseTriggerButton,
		"zenith-mouse-trigger-mode": (v: unknown) =>
			setMouseTriggerMode(v === "click" ? "click" : "hold"),
		"zenith-mouse-placement": (v: unknown) =>
			setMousePlacement(v === "center" ? "center" : "cursor"),
		"zenith-mouse-monitor": (v: unknown) =>
			setMouseMonitor(v === "primary" ? "primary" : "cursor"),
		"zenith-mouse-selection-mode": (v: unknown) =>
			setMouseSelectionMode(v === "cursor" ? "cursor" : "area"),
		"zenith-mouse-area-wedges": setMouseAreaWedges,
		"zenith-mouse-instant-activate": (v: unknown) =>
			setMouseInstantActivate(v === "dwell" ? "dwell" : "off"),
		"zenith-mouse-instant-dwell-ms": setMouseInstantDwellMs,
		"zenith-mouse-instant-sensitivity": (v: unknown) =>
			setMouseInstantSensitivity(v === "low" || v === "high" ? v : "medium"),
		"zenith-mouse-number-launch": setMouseNumberLaunch,
		"zenith-mouse-number-labels": setMouseNumberLabels,
		"zenith-mouse-workspace-peek": setMouseWorkspacePeek,
		"zenith-mouse-workspace-peek-style": (v: unknown) =>
			setMouseWorkspacePeekStyle(v === "ring" ? "ring" : "fan"),
		"zenith-mouse-workspace-peek-delay-ms": setMouseWorkspacePeekDelayMs,
		"zenith-mouse-game-mode-enabled": setMouseGameModeEnabled,
		"zenith-mouse-game-mode-scope": (v: unknown) =>
			setMouseGameModeScope(v === "list" ? "list" : "all"),
		"zenith-mouse-game-mode-blocked-apps": setMouseGameModeBlockedApps,
		"zenith-mouse-game-mode-auto-detect": setMouseGameModeAutoDetect,
		"zenith-mouse-sound-enabled": setMouseSoundEnabled,
		"zenith-mouse-sound-volume": setMouseSoundVolume,
		"zenith-mouse-menu-radius": setMouseMenuRadius,
		"zenith-mouse-icon-size": setMouseIconSize,
		"zenith-mouse-app-spacing": setMouseAppSpacing,
		"zenith-mouse-backdrop-opacity": setMouseBackdropOpacity,
		"zenith-mouse-hover-color": setMouseHoverColor,
		"zenith-mouse-activation-threshold": setMouseActivationThreshold,
		"zenith-mouse-show-labels": setMouseShowLabels,
		"zenith-mouse-always-show-labels": setMouseAlwaysShowLabels,
		"zenith-mouse-show-workspace-pill": setMouseShowWorkspacePill,
		"zenith-mouse-open-sound": setMouseOpenSound,
		"zenith-mouse-hover-sound": setMouseHoverSound
	};

	return {
		mouseRadialEnabled,
		toggleMouseRadial,
		mouseTriggerButton,
		handleMouseTriggerButtonChange,
		mouseTriggerMode,
		handleMouseTriggerModeChange,
		mousePlacement,
		handleMousePlacementChange,
		mouseMonitor,
		handleMouseMonitorChange,
		mouseSelectionMode,
		handleMouseSelectionModeChange,
		mouseAreaWedges,
		toggleMouseAreaWedges,
		mouseInstantActivate,
		handleMouseInstantActivateChange,
		mouseInstantDwellMs,
		handleMouseInstantDwellMsChange,
		mouseInstantSensitivity,
		handleMouseInstantSensitivityChange,
		mouseNumberLaunch,
		toggleMouseNumberLaunch,
		mouseNumberLabels,
		toggleMouseNumberLabels,
		mouseWorkspacePeek,
		toggleMouseWorkspacePeek,
		mouseWorkspacePeekStyle,
		handleMouseWorkspacePeekStyleChange,
		mouseWorkspacePeekDelayMs,
		handleMouseWorkspacePeekDelayMsChange,
		mouseGameModeEnabled,
		toggleMouseGameMode,
		mouseGameModeScope,
		handleMouseGameModeScopeChange,
		mouseGameModeBlockedApps,
		handleMouseGameModeBlockedAppsChange,
		mouseGameModeAutoDetect,
		toggleMouseGameModeAutoDetect,
		mouseSoundEnabled,
		toggleMouseSound,
		mouseSoundVolume,
		handleMouseSoundVolumeChange,
		mouseMenuRadius,
		handleMouseMenuRadiusChange,
		mouseIconSize,
		handleMouseIconSizeChange,
		mouseAppSpacing,
		handleMouseAppSpacingChange,
		mouseBackdropOpacity,
		handleMouseBackdropOpacityChange,
		mouseHoverColor,
		handleMouseHoverColorChange,
		mouseActivationThreshold,
		handleMouseActivationThresholdChange,
		mouseShowLabels,
		toggleMouseShowLabels,
		mouseAlwaysShowLabels,
		toggleMouseAlwaysShowLabels,
		mouseShowWorkspacePill,
		toggleMouseShowWorkspacePill,
		mouseOpenSound,
		handleMouseOpenSoundChange,
		mouseHoverSound,
		handleMouseHoverSoundChange,
		applyLoaded,
		syncHandlers
	};
}
