import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ConverterPhase } from "../../components/ConverterDonut";
import { reloadIfMirrorWasStale } from "../../hooks/settingsMirror";
import { useSettingsSync } from "../../hooks/useSettingsSync";
import { DEFAULT_WHEEL_CONFIG, DEFAULT_WORKSPACES, type RadialWheelConfig } from "../../radial/types";

export function useOverlaySettings() {
	// Mouse Radial Menu settings
	const [mouseRadialEnabled, setMouseRadialEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-radial-enabled") !== "false"
	);
	const [mouseTriggerMode, setMouseTriggerMode] = useState<"hold" | "click">(
		() => (localStorage.getItem("zenith-mouse-trigger-mode") === "click" ? "click" : "hold")
	);
	const [mousePlacement, setMousePlacement] = useState<"cursor" | "center">(
		() => (localStorage.getItem("zenith-mouse-placement") === "center" ? "center" : "cursor")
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
	const [mouseInstantDwellMs, setMouseInstantDwellMs] = useState(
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
	const [mouseWorkspacePeekDelayMs, setMouseWorkspacePeekDelayMs] = useState(
		() => parseInt(localStorage.getItem("zenith-mouse-workspace-peek-delay-ms") || "220", 10)
	);
	const [mouseSoundEnabled, setMouseSoundEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-sound-enabled") !== "false"
	);
	const [mouseSoundVolume, setMouseSoundVolume] = useState(
		() => parseInt(localStorage.getItem("zenith-mouse-sound-volume") || "70", 10)
	);
	const [mouseWorkspacesJson, setMouseWorkspacesJson] = useState<string>(
		() => localStorage.getItem("zenith-mouse-workspaces") || JSON.stringify(DEFAULT_WORKSPACES)
	);
	const [mouseActiveWorkspaceId, setMouseActiveWorkspaceId] = useState<string>(
		() => localStorage.getItem("zenith-mouse-active-workspace") || "main"
	);
	const [mouseWheelConfig, setMouseWheelConfig] = useState<RadialWheelConfig>(() => ({
		menuRadius: parseInt(
			localStorage.getItem("zenith-mouse-menu-radius") || String(DEFAULT_WHEEL_CONFIG.menuRadius),
			10
		),
		iconSize: parseInt(
			localStorage.getItem("zenith-mouse-icon-size") || String(DEFAULT_WHEEL_CONFIG.iconSize),
			10
		),
		appSpacing: parseInt(
			localStorage.getItem("zenith-mouse-app-spacing") || String(DEFAULT_WHEEL_CONFIG.appSpacing),
			10
		),
		backdropOpacity: parseFloat(
			localStorage.getItem("zenith-mouse-backdrop-opacity") ||
				String(DEFAULT_WHEEL_CONFIG.backdropOpacity)
		),
		hoverColor:
			localStorage.getItem("zenith-mouse-hover-color") || DEFAULT_WHEEL_CONFIG.hoverColor,
		activationThreshold: parseInt(
			localStorage.getItem("zenith-mouse-activation-threshold") ||
				String(DEFAULT_WHEEL_CONFIG.activationThreshold),
			10
		),
		showLabels: localStorage.getItem("zenith-mouse-show-labels") !== "false",
		alwaysShowAppLabels: localStorage.getItem("zenith-mouse-always-show-labels") === "true",
		showWorkspacePill: localStorage.getItem("zenith-mouse-show-workspace-pill") !== "false",
		openSoundId:
			(localStorage.getItem("zenith-mouse-open-sound") as RadialWheelConfig["openSoundId"]) ||
			DEFAULT_WHEEL_CONFIG.openSoundId,
		hoverSoundId:
			(localStorage.getItem("zenith-mouse-hover-sound") as RadialWheelConfig["hoverSoundId"]) ||
			DEFAULT_WHEEL_CONFIG.hoverSoundId
	}));

	// Volume / Brightness / Scale settings
	const [volumeOverlayEnabled, setVolumeOverlayEnabled] = useState(
		() => localStorage.getItem("zenith-volume-overlay-enabled") !== "false"
	);
	const [volumeEdgeEnabled, setVolumeEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-volume-edge-enabled") !== "false"
	);
	const [brightnessOverlayEnabled, setBrightnessOverlayEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-overlay-enabled") !== "false"
	);
	const [brightnessEdgeEnabled, setBrightnessEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-edge-enabled") !== "false"
	);
	const [scale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("zenith-scale") || "1.0")
	);

	// Converter settings
	const [converterEnabled, setConverterEnabled] = useState(
		() => localStorage.getItem("zenith-converter-enabled") !== "false"
	);
	const [converterBrowserDrag, setConverterBrowserDrag] = useState(
		() => localStorage.getItem("zenith-converter-browser-drag") !== "false"
	);
	const [converterOutputMode, setConverterOutputMode] = useState<"next-to-source" | "folder">(() =>
		localStorage.getItem("zenith-converter-output-mode") === "folder"
			? "folder"
			: "next-to-source"
	);
	const [converterOutputFolder, setConverterOutputFolder] = useState(
		() => localStorage.getItem("zenith-converter-output-folder") || ""
	);

	// Load scale, HUD edge/overlay, radial, and converter settings from backend
	useEffect(() => {
		let disposed = false;
		invoke<Record<string, unknown>>("load_settings")
			.then(async (settings) => {
				if (disposed) return;
				if (await reloadIfMirrorWasStale(settings)) return;
				if (disposed || !settings) return;
				if (settings["zenith-scale"] !== undefined) {
					setScale(parseFloat(String(settings["zenith-scale"])));
				}
				if (settings["zenith-brightness-overlay-enabled"] !== undefined) {
					setBrightnessOverlayEnabled(String(settings["zenith-brightness-overlay-enabled"]) === "true");
				}
				if (settings["zenith-brightness-edge-enabled"] !== undefined) {
					setBrightnessEdgeEnabled(String(settings["zenith-brightness-edge-enabled"]) !== "false");
				}
				if (settings["zenith-volume-overlay-enabled"] !== undefined) {
					setVolumeOverlayEnabled(String(settings["zenith-volume-overlay-enabled"]) === "true");
				}
				if (settings["zenith-volume-edge-enabled"] !== undefined) {
					setVolumeEdgeEnabled(String(settings["zenith-volume-edge-enabled"]) !== "false");
				}
				if (settings["zenith-mouse-radial-enabled"] !== undefined) {
					setMouseRadialEnabled(settings["zenith-mouse-radial-enabled"] !== "false");
				}
				if (settings["zenith-mouse-trigger-mode"] !== undefined) {
					setMouseTriggerMode(settings["zenith-mouse-trigger-mode"] === "click" ? "click" : "hold");
				}
				if (settings["zenith-mouse-placement"] !== undefined) {
					setMousePlacement(settings["zenith-mouse-placement"] === "center" ? "center" : "cursor");
				}
				if (settings["zenith-mouse-selection-mode"] !== undefined) {
					setMouseSelectionMode(settings["zenith-mouse-selection-mode"] === "cursor" ? "cursor" : "area");
				}
				if (settings["zenith-mouse-area-wedges"] !== undefined) {
					setMouseAreaWedges(settings["zenith-mouse-area-wedges"] !== "false");
				}
				if (settings["zenith-mouse-instant-activate"] !== undefined) {
					setMouseInstantActivate(settings["zenith-mouse-instant-activate"] === "dwell" ? "dwell" : "off");
				}
				if (settings["zenith-mouse-instant-dwell-ms"] !== undefined) {
					setMouseInstantDwellMs(parseInt(String(settings["zenith-mouse-instant-dwell-ms"]), 10) || 220);
				}
				if (settings["zenith-mouse-instant-sensitivity"] !== undefined) {
					const s = settings["zenith-mouse-instant-sensitivity"];
					setMouseInstantSensitivity(s === "low" || s === "high" ? s : "medium");
				}
				if (settings["zenith-mouse-number-launch"] !== undefined) {
					setMouseNumberLaunch(settings["zenith-mouse-number-launch"] !== "false");
				}
				if (settings["zenith-mouse-number-labels"] !== undefined) {
					setMouseNumberLabels(settings["zenith-mouse-number-labels"] !== "false");
				}
				if (settings["zenith-mouse-workspace-peek"] !== undefined) {
					setMouseWorkspacePeek(settings["zenith-mouse-workspace-peek"] !== "false");
				}
				if (settings["zenith-mouse-workspace-peek-style"] !== undefined) {
					setMouseWorkspacePeekStyle(settings["zenith-mouse-workspace-peek-style"] === "ring" ? "ring" : "fan");
				}
				if (settings["zenith-mouse-workspace-peek-delay-ms"] !== undefined) {
					setMouseWorkspacePeekDelayMs(
						parseInt(String(settings["zenith-mouse-workspace-peek-delay-ms"]), 10) || 220
					);
				}
				if (settings["zenith-mouse-sound-enabled"] !== undefined) {
					setMouseSoundEnabled(settings["zenith-mouse-sound-enabled"] !== "false");
				}
				if (settings["zenith-mouse-sound-volume"] !== undefined) {
					setMouseSoundVolume(parseInt(String(settings["zenith-mouse-sound-volume"]), 10) || 70);
				}
				if (typeof settings["zenith-mouse-workspaces"] === "string") {
					setMouseWorkspacesJson(settings["zenith-mouse-workspaces"]);
				}
				if (typeof settings["zenith-mouse-active-workspace"] === "string") {
					setMouseActiveWorkspaceId(settings["zenith-mouse-active-workspace"]);
				}
				setMouseWheelConfig((prev) => ({
					...prev,
					...(settings["zenith-mouse-menu-radius"] !== undefined
						? { menuRadius: parseInt(String(settings["zenith-mouse-menu-radius"]), 10) || prev.menuRadius }
						: null),
					...(settings["zenith-mouse-icon-size"] !== undefined
						? { iconSize: parseInt(String(settings["zenith-mouse-icon-size"]), 10) || prev.iconSize }
						: null),
					...(settings["zenith-mouse-app-spacing"] !== undefined
						? { appSpacing: parseInt(String(settings["zenith-mouse-app-spacing"]), 10) || prev.appSpacing }
						: null),
					...(settings["zenith-mouse-backdrop-opacity"] !== undefined
						? { backdropOpacity: parseFloat(String(settings["zenith-mouse-backdrop-opacity"])) }
						: null),
					...(settings["zenith-mouse-hover-color"] !== undefined
						? { hoverColor: String(settings["zenith-mouse-hover-color"]) }
						: null),
					...(settings["zenith-mouse-activation-threshold"] !== undefined
						? {
								activationThreshold:
									parseInt(String(settings["zenith-mouse-activation-threshold"]), 10) ||
									prev.activationThreshold
							}
						: null),
					...(settings["zenith-mouse-show-labels"] !== undefined
						? { showLabels: settings["zenith-mouse-show-labels"] !== "false" }
						: null),
					...(settings["zenith-mouse-always-show-labels"] !== undefined
						? { alwaysShowAppLabels: settings["zenith-mouse-always-show-labels"] === "true" }
						: null),
					...(settings["zenith-mouse-show-workspace-pill"] !== undefined
						? { showWorkspacePill: settings["zenith-mouse-show-workspace-pill"] !== "false" }
						: null),
					...(settings["zenith-mouse-open-sound"] !== undefined
						? { openSoundId: settings["zenith-mouse-open-sound"] as RadialWheelConfig["openSoundId"] }
						: null),
					...(settings["zenith-mouse-hover-sound"] !== undefined
						? { hoverSoundId: settings["zenith-mouse-hover-sound"] as RadialWheelConfig["hoverSoundId"] }
						: null)
				}));
				if (settings["zenith-converter-enabled"] !== undefined) {
					setConverterEnabled(settings["zenith-converter-enabled"] !== "false");
				}
				if (settings["zenith-converter-browser-drag"] !== undefined) {
					setConverterBrowserDrag(settings["zenith-converter-browser-drag"] !== "false");
				}
				if (settings["zenith-converter-output-mode"] !== undefined) {
					setConverterOutputMode(
						settings["zenith-converter-output-mode"] === "folder" ? "folder" : "next-to-source"
					);
				}
				if (typeof settings["zenith-converter-output-folder"] === "string") {
					setConverterOutputFolder(settings["zenith-converter-output-folder"]);
				}
			})
			.catch(console.error);
		return () => {
			disposed = true;
		};
	}, []);

	useSettingsSync({
		"zenith-volume-overlay-enabled": setVolumeOverlayEnabled,
		"zenith-volume-edge-enabled": setVolumeEdgeEnabled,
		"zenith-brightness-overlay-enabled": setBrightnessOverlayEnabled,
		"zenith-brightness-edge-enabled": setBrightnessEdgeEnabled,
		"zenith-scale": setScale,
		"zenith-mouse-radial-enabled": setMouseRadialEnabled,
		"zenith-mouse-trigger-mode": (v: unknown) => setMouseTriggerMode(v === "click" ? "click" : "hold"),
		"zenith-mouse-placement": (v: unknown) => setMousePlacement(v === "center" ? "center" : "cursor"),
		"zenith-mouse-selection-mode": (v: unknown) => setMouseSelectionMode(v === "cursor" ? "cursor" : "area"),
		"zenith-mouse-area-wedges": setMouseAreaWedges,
		"zenith-mouse-instant-activate": (v: unknown) => setMouseInstantActivate(v === "dwell" ? "dwell" : "off"),
		"zenith-mouse-instant-dwell-ms": setMouseInstantDwellMs,
		"zenith-mouse-instant-sensitivity": (v: unknown) =>
			setMouseInstantSensitivity(v === "low" || v === "high" ? v : "medium"),
		"zenith-mouse-number-launch": setMouseNumberLaunch,
		"zenith-mouse-number-labels": setMouseNumberLabels,
		"zenith-mouse-workspace-peek": setMouseWorkspacePeek,
		"zenith-mouse-workspace-peek-style": (v: unknown) =>
			setMouseWorkspacePeekStyle(v === "ring" ? "ring" : "fan"),
		"zenith-mouse-workspace-peek-delay-ms": setMouseWorkspacePeekDelayMs,
		"zenith-mouse-sound-enabled": setMouseSoundEnabled,
		"zenith-mouse-sound-volume": setMouseSoundVolume,
		"zenith-mouse-workspaces": (v: unknown) => {
			if (v !== null && v !== undefined) setMouseWorkspacesJson(String(v));
		},
		"zenith-mouse-active-workspace": (v: unknown) => {
			if (v !== null && v !== undefined) setMouseActiveWorkspaceId(String(v));
		},
		"zenith-mouse-menu-radius": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, menuRadius: Number(v) || prev.menuRadius })),
		"zenith-mouse-icon-size": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, iconSize: Number(v) || prev.iconSize })),
		"zenith-mouse-app-spacing": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, appSpacing: Number(v) || prev.appSpacing })),
		"zenith-mouse-backdrop-opacity": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				backdropOpacity: typeof v === "number" ? v : parseFloat(String(v)) || prev.backdropOpacity
			})),
		"zenith-mouse-hover-color": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, hoverColor: String(v || prev.hoverColor) })),
		"zenith-mouse-activation-threshold": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				activationThreshold: Number(v) || prev.activationThreshold
			})),
		"zenith-mouse-show-labels": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, showLabels: v !== false && v !== "false" })),
		"zenith-mouse-always-show-labels": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, alwaysShowAppLabels: v === true || v === "true" })),
		"zenith-mouse-show-workspace-pill": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, showWorkspacePill: v !== false && v !== "false" })),
		"zenith-mouse-open-sound": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				openSoundId: String(v || prev.openSoundId) as RadialWheelConfig["openSoundId"]
			})),
		"zenith-mouse-hover-sound": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				hoverSoundId: String(v || prev.hoverSoundId) as RadialWheelConfig["hoverSoundId"]
			})),
		"zenith-converter-enabled": setConverterEnabled,
		"zenith-converter-browser-drag": setConverterBrowserDrag,
		"zenith-converter-output-mode": (v: unknown) =>
			setConverterOutputMode(v === "folder" ? "folder" : "next-to-source"),
		"zenith-converter-output-folder": (v: unknown) =>
			setConverterOutputFolder(v !== null && v !== undefined ? String(v) : "")
	});

	const volumeOverlayEnabledRef = useRef(volumeOverlayEnabled);
	volumeOverlayEnabledRef.current = volumeOverlayEnabled;
	const volumeEdgeEnabledRef = useRef(volumeEdgeEnabled);
	volumeEdgeEnabledRef.current = volumeEdgeEnabled;
	const brightnessOverlayEnabledRef = useRef(brightnessOverlayEnabled);
	brightnessOverlayEnabledRef.current = brightnessOverlayEnabled;
	const brightnessEdgeEnabledRef = useRef(brightnessEdgeEnabled);
	brightnessEdgeEnabledRef.current = brightnessEdgeEnabled;
	const mouseRadialEnabledRef = useRef(mouseRadialEnabled);
	mouseRadialEnabledRef.current = mouseRadialEnabled;

	return {
		mouseRadialEnabled,
		mouseTriggerMode,
		mousePlacement,
		mouseSelectionMode,
		mouseAreaWedges,
		mouseInstantActivate,
		mouseInstantDwellMs,
		mouseInstantSensitivity,
		mouseNumberLaunch,
		mouseNumberLabels,
		mouseWorkspacePeek,
		mouseWorkspacePeekStyle,
		mouseWorkspacePeekDelayMs,
		mouseSoundEnabled,
		mouseSoundVolume,
		mouseWorkspacesJson,
		mouseActiveWorkspaceId,
		mouseWheelConfig,
		volumeOverlayEnabled,
		brightnessOverlayEnabled,
		scale,
		converterEnabled,
		converterBrowserDrag,
		converterOutputMode,
		converterOutputFolder,
		volumeOverlayEnabledRef,
		volumeEdgeEnabledRef,
		brightnessOverlayEnabledRef,
		brightnessEdgeEnabledRef,
		mouseRadialEnabledRef
	};
}

export type { ConverterPhase };
