import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Layers, MousePointer, Palette, Volume2 } from "lucide-react";
import { useI18n } from "../i18n";
import { isRadialSoundId, type RadialSoundId } from "../radial/radialSound";
import { DEFAULT_WORKSPACES, type RadialWheelConfig, type RadialWorkspace } from "../radial/types";
import { ZenithLogo } from "../radial/ZenithLogo";
import { MouseAppearanceSubTab } from "./mouse/MouseAppearanceSubTab";
import type { MouseSubTab } from "./mouse/mousePresets";
import { MouseSoundSubTab } from "./mouse/MouseSoundSubTab";
import { MouseTriggerSubTab } from "./mouse/MouseTriggerSubTab";
import { MouseWorkspacesSubTab } from "./mouse/MouseWorkspacesSubTab";

export interface MouseTabProps {
	mouseRadialEnabled: boolean;
	toggleMouseRadial: () => void;
	mouseTriggerButton: string;
	handleMouseTriggerButtonChange: (btn: string) => void;
	mouseTriggerMode: "hold" | "click";
	handleMouseTriggerModeChange: (mode: "hold" | "click") => void;
	mousePlacement: "cursor" | "center";
	handleMousePlacementChange: (placement: "cursor" | "center") => void;
	mouseMonitor: "cursor" | "primary";
	handleMouseMonitorChange: (monitor: "cursor" | "primary") => void;
	mouseSelectionMode: "area" | "cursor";
	handleMouseSelectionModeChange: (mode: "area" | "cursor") => void;
	mouseAreaWedges: boolean;
	toggleMouseAreaWedges: () => void;
	mouseInstantActivate: "off" | "dwell";
	handleMouseInstantActivateChange: (val: "off" | "dwell") => void;
	mouseInstantDwellMs: number;
	handleMouseInstantDwellMsChange: (val: number) => void;
	mouseInstantSensitivity: "low" | "medium" | "high";
	handleMouseInstantSensitivityChange: (val: "low" | "medium" | "high") => void;
	mouseNumberLaunch: boolean;
	toggleMouseNumberLaunch: () => void;
	mouseNumberLabels: boolean;
	toggleMouseNumberLabels: () => void;
	mouseWorkspacePeek: boolean;
	toggleMouseWorkspacePeek: () => void;
	mouseWorkspacePeekStyle: "fan" | "ring";
	handleMouseWorkspacePeekStyleChange: (style: "fan" | "ring") => void;
	mouseWorkspacePeekDelayMs: number;
	handleMouseWorkspacePeekDelayMsChange: (val: number) => void;
	mouseGameModeEnabled: boolean;
	toggleMouseGameMode: () => void;
	mouseGameModeScope: "all" | "list";
	handleMouseGameModeScopeChange: (scope: "all" | "list") => void;
	mouseGameModeBlockedApps: string;
	handleMouseGameModeBlockedAppsChange: (apps: string) => void;
	mouseGameModeAutoDetect: boolean;
	toggleMouseGameModeAutoDetect: () => void;
	mouseSoundEnabled: boolean;
	toggleMouseSound: () => void;
	mouseSoundVolume: number;
	handleMouseSoundVolumeChange: (val: number) => void;
	mouseMenuRadius: number;
	handleMouseMenuRadiusChange: (val: number) => void;
	mouseIconSize: number;
	handleMouseIconSizeChange: (val: number) => void;
	mouseAppSpacing: number;
	handleMouseAppSpacingChange: (val: number) => void;
	mouseBackdropOpacity: number;
	handleMouseBackdropOpacityChange: (val: number) => void;
	mouseHoverColor: string;
	handleMouseHoverColorChange: (val: string) => void;
	mouseActivationThreshold: number;
	handleMouseActivationThresholdChange: (val: number) => void;
	mouseShowLabels: boolean;
	toggleMouseShowLabels: () => void;
	mouseAlwaysShowLabels: boolean;
	toggleMouseAlwaysShowLabels: () => void;
	mouseShowWorkspacePill: boolean;
	toggleMouseShowWorkspacePill: () => void;
	mouseOpenSound: string;
	handleMouseOpenSoundChange: (val: string) => void;
	mouseHoverSound: string;
	handleMouseHoverSoundChange: (val: string) => void;
}

export function MouseTab({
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
	handleMouseHoverSoundChange
}: MouseTabProps) {
	const { t } = useI18n();
	const m = t.mouse;
	const [subTab, setSubTab] = useState<MouseSubTab>("workspaces");
	const [recording, setRecording] = useState(false);

	const [workspaces, setWorkspaces] = useState<RadialWorkspace[]>(() => {
		try {
			const stored = localStorage.getItem("zenith-mouse-workspaces");
			return stored ? JSON.parse(stored) : DEFAULT_WORKSPACES;
		} catch {
			return DEFAULT_WORKSPACES;
		}
	});
	const [selectedWsIndex, setSelectedWsIndex] = useState(0);

	// Listen for recorded mouse button from backend hook
	useEffect(() => {
		let disposed = false;
		let unlisten: (() => void) | undefined;

		listen<string>("mouse-trigger-recorded", (event) => {
			if (disposed) return;
			setRecording(false);
			if (event.payload) {
				handleMouseTriggerButtonChange(event.payload);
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
	}, [handleMouseTriggerButtonChange]);

	const wheelConfig: Partial<RadialWheelConfig> = useMemo(
		() => ({
			menuRadius: mouseMenuRadius,
			iconSize: mouseIconSize,
			appSpacing: mouseAppSpacing,
			backdropOpacity: mouseBackdropOpacity,
			hoverColor: mouseHoverColor,
			activationThreshold: mouseActivationThreshold,
			showLabels: mouseShowLabels,
			alwaysShowAppLabels: mouseAlwaysShowLabels,
			showWorkspacePill: mouseShowWorkspacePill,
			openSoundId: (isRadialSoundId(mouseOpenSound) ? mouseOpenSound : "sub-tick") as RadialSoundId,
			hoverSoundId: (isRadialSoundId(mouseHoverSound) ? mouseHoverSound : "sub-tick") as RadialSoundId
		}),
		[
			mouseMenuRadius,
			mouseIconSize,
			mouseAppSpacing,
			mouseBackdropOpacity,
			mouseHoverColor,
			mouseActivationThreshold,
			mouseShowLabels,
			mouseAlwaysShowLabels,
			mouseShowWorkspacePill,
			mouseOpenSound,
			mouseHoverSound
		]
	);

	const saveWorkspaces = (updated: RadialWorkspace[]) => {
		setWorkspaces(updated);
		const json = JSON.stringify(updated);
		localStorage.setItem("zenith-mouse-workspaces", json);
		invoke("save_setting", { key: "zenith-mouse-workspaces", value: json }).catch(() => {});
	};

	const currentWs = workspaces[selectedWsIndex] || workspaces[0] || DEFAULT_WORKSPACES[0];

	const handleRecordClick = () => {
		if (recording) {
			setRecording(false);
			invoke("stop_mouse_recording").catch(() => {});
		} else {
			setRecording(true);
			invoke("start_mouse_recording").catch(() => {});
		}
	};

	const formatTriggerLabel = (btn: string) => {
		return m.triggers[btn as keyof typeof m.triggers] || btn;
	};

	return (
		<div className="zn-mouse-tab-root">
			{/* Top Header Bar */}
			<div className="zn-mouse-header-card">
				<div className="zn-mouse-header-left">
					<div className="zn-mouse-logo-badge">
						<ZenithLogo size={20} />
					</div>
					<div>
						<div className="zn-mouse-header-title">
							<span>{m.headerTitle}</span>
							<span className="zn-mouse-trigger-pill">{formatTriggerLabel(mouseTriggerButton)}</span>
						</div>
						<div className="zn-mouse-header-sub">{m.headerSub}</div>
					</div>
				</div>

				<div className="zn-mouse-header-actions">
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={mouseRadialEnabled}
							onChange={toggleMouseRadial}
						/>
						<span className="slider"></span>
					</label>
				</div>
			</div>

			{/* Sub-Navigation Pills & Subtabs (only shown when feature is enabled) */}
			{mouseRadialEnabled && (
				<div
					style={{
						display: "flex",
						flexDirection: "column",
						gap: 10,
						animation: "znDrawerFadeIn 180ms ease"
					}}
				>
					<div className="zn-mouse-subnav">
						<button
							type="button"
							className={`zn-mouse-subnav-btn ${subTab === "workspaces" ? "active" : ""}`}
							onClick={() => setSubTab("workspaces")}
						>
							<Layers size={13} />
							<span>{m.subtabs.workspaces}</span>
						</button>
						<button
							type="button"
							className={`zn-mouse-subnav-btn ${subTab === "trigger" ? "active" : ""}`}
							onClick={() => setSubTab("trigger")}
						>
							<MousePointer size={13} />
							<span>{m.subtabs.trigger}</span>
						</button>
						<button
							type="button"
							className={`zn-mouse-subnav-btn ${subTab === "appearance" ? "active" : ""}`}
							onClick={() => setSubTab("appearance")}
						>
							<Palette size={13} />
							<span>{m.subtabs.appearance}</span>
						</button>
						<button
							type="button"
							className={`zn-mouse-subnav-btn ${subTab === "sound" ? "active" : ""}`}
							onClick={() => setSubTab("sound")}
						>
							<Volume2 size={13} />
							<span>{m.subtabs.sound}</span>
						</button>
					</div>

					{subTab === "workspaces" && (
						<MouseWorkspacesSubTab
							workspaces={workspaces}
							selectedWsIndex={selectedWsIndex}
							setSelectedWsIndex={setSelectedWsIndex}
							currentWs={currentWs}
							wheelConfig={wheelConfig}
							mouseAreaWedges={mouseAreaWedges}
							saveWorkspaces={saveWorkspaces}
						/>
					)}

					{subTab === "appearance" && (
						<MouseAppearanceSubTab
							currentWs={currentWs}
							wheelConfig={wheelConfig}
							mouseAreaWedges={mouseAreaWedges}
							toggleMouseAreaWedges={toggleMouseAreaWedges}
							mouseHoverColor={mouseHoverColor}
							handleMouseHoverColorChange={handleMouseHoverColorChange}
							mouseMenuRadius={mouseMenuRadius}
							handleMouseMenuRadiusChange={handleMouseMenuRadiusChange}
							mouseIconSize={mouseIconSize}
							handleMouseIconSizeChange={handleMouseIconSizeChange}
							mouseAppSpacing={mouseAppSpacing}
							handleMouseAppSpacingChange={handleMouseAppSpacingChange}
							mouseActivationThreshold={mouseActivationThreshold}
							handleMouseActivationThresholdChange={handleMouseActivationThresholdChange}
							mouseBackdropOpacity={mouseBackdropOpacity}
							handleMouseBackdropOpacityChange={handleMouseBackdropOpacityChange}
							mouseShowLabels={mouseShowLabels}
							toggleMouseShowLabels={toggleMouseShowLabels}
							mouseAlwaysShowLabels={mouseAlwaysShowLabels}
							toggleMouseAlwaysShowLabels={toggleMouseAlwaysShowLabels}
							mouseNumberLabels={mouseNumberLabels}
							toggleMouseNumberLabels={toggleMouseNumberLabels}
							mouseShowWorkspacePill={mouseShowWorkspacePill}
							toggleMouseShowWorkspacePill={toggleMouseShowWorkspacePill}
						/>
					)}

					{subTab === "trigger" && (
						<MouseTriggerSubTab
							recording={recording}
							onRecordClick={handleRecordClick}
							mouseTriggerButton={mouseTriggerButton}
							handleMouseTriggerButtonChange={handleMouseTriggerButtonChange}
							mouseTriggerMode={mouseTriggerMode}
							handleMouseTriggerModeChange={handleMouseTriggerModeChange}
							mousePlacement={mousePlacement}
							handleMousePlacementChange={handleMousePlacementChange}
							mouseMonitor={mouseMonitor}
							handleMouseMonitorChange={handleMouseMonitorChange}
							mouseSelectionMode={mouseSelectionMode}
							handleMouseSelectionModeChange={handleMouseSelectionModeChange}
							mouseNumberLaunch={mouseNumberLaunch}
							toggleMouseNumberLaunch={toggleMouseNumberLaunch}
							mouseWorkspacePeek={mouseWorkspacePeek}
							toggleMouseWorkspacePeek={toggleMouseWorkspacePeek}
							mouseWorkspacePeekStyle={mouseWorkspacePeekStyle}
							handleMouseWorkspacePeekStyleChange={handleMouseWorkspacePeekStyleChange}
							mouseWorkspacePeekDelayMs={mouseWorkspacePeekDelayMs}
							handleMouseWorkspacePeekDelayMsChange={handleMouseWorkspacePeekDelayMsChange}
							mouseInstantActivate={mouseInstantActivate}
							handleMouseInstantActivateChange={handleMouseInstantActivateChange}
							mouseInstantDwellMs={mouseInstantDwellMs}
							handleMouseInstantDwellMsChange={handleMouseInstantDwellMsChange}
							mouseInstantSensitivity={mouseInstantSensitivity}
							handleMouseInstantSensitivityChange={handleMouseInstantSensitivityChange}
							mouseGameModeEnabled={mouseGameModeEnabled}
							toggleMouseGameMode={toggleMouseGameMode}
							mouseGameModeScope={mouseGameModeScope}
							handleMouseGameModeScopeChange={handleMouseGameModeScopeChange}
							mouseGameModeBlockedApps={mouseGameModeBlockedApps}
							handleMouseGameModeBlockedAppsChange={handleMouseGameModeBlockedAppsChange}
							mouseGameModeAutoDetect={mouseGameModeAutoDetect}
							toggleMouseGameModeAutoDetect={toggleMouseGameModeAutoDetect}
						/>
					)}

					{subTab === "sound" && (
						<MouseSoundSubTab
							mouseSoundEnabled={mouseSoundEnabled}
							toggleMouseSound={toggleMouseSound}
							mouseSoundVolume={mouseSoundVolume}
							handleMouseSoundVolumeChange={handleMouseSoundVolumeChange}
							mouseOpenSound={mouseOpenSound}
							handleMouseOpenSoundChange={handleMouseOpenSoundChange}
							mouseHoverSound={mouseHoverSound}
							handleMouseHoverSoundChange={handleMouseHoverSoundChange}
							mouseHoverColor={mouseHoverColor}
						/>
					)}
				</div>
			)}
		</div>
	);
}
