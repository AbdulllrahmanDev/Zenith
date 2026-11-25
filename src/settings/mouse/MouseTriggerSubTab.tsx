import {
	Compass,
	Hand,
	Hash,
	Layers,
	Monitor,
	MousePointer,
	Play,
	Shield,
	Sliders,
	Sparkles
} from "lucide-react";
import { SettingRow } from "../SettingRow";
import { ZenithSelect } from "../../components/ZenithSelect";
import { useI18n } from "../../i18n";

export interface MouseTriggerSubTabProps {
	recording: boolean;
	onRecordClick: () => void;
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
	mouseNumberLaunch: boolean;
	toggleMouseNumberLaunch: () => void;
	mouseWorkspacePeek: boolean;
	toggleMouseWorkspacePeek: () => void;
	mouseWorkspacePeekStyle: "fan" | "ring";
	handleMouseWorkspacePeekStyleChange: (style: "fan" | "ring") => void;
	mouseWorkspacePeekDelayMs: number;
	handleMouseWorkspacePeekDelayMsChange: (val: number) => void;
	mouseInstantActivate: "off" | "dwell";
	handleMouseInstantActivateChange: (val: "off" | "dwell") => void;
	mouseInstantDwellMs: number;
	handleMouseInstantDwellMsChange: (val: number) => void;
	mouseInstantSensitivity: "low" | "medium" | "high";
	handleMouseInstantSensitivityChange: (val: "low" | "medium" | "high") => void;
	mouseGameModeEnabled: boolean;
	toggleMouseGameMode: () => void;
	mouseGameModeScope: "all" | "list";
	handleMouseGameModeScopeChange: (scope: "all" | "list") => void;
	mouseGameModeBlockedApps: string;
	handleMouseGameModeBlockedAppsChange: (apps: string) => void;
	mouseGameModeAutoDetect: boolean;
	toggleMouseGameModeAutoDetect: () => void;
}

export function MouseTriggerSubTab({
	recording,
	onRecordClick,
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
	mouseNumberLaunch,
	toggleMouseNumberLaunch,
	mouseWorkspacePeek,
	toggleMouseWorkspacePeek,
	mouseWorkspacePeekStyle,
	handleMouseWorkspacePeekStyleChange,
	mouseWorkspacePeekDelayMs,
	handleMouseWorkspacePeekDelayMsChange,
	mouseInstantActivate,
	handleMouseInstantActivateChange,
	mouseInstantDwellMs,
	handleMouseInstantDwellMsChange,
	mouseInstantSensitivity,
	handleMouseInstantSensitivityChange,
	mouseGameModeEnabled,
	toggleMouseGameMode,
	mouseGameModeScope,
	handleMouseGameModeScopeChange,
	mouseGameModeBlockedApps,
	handleMouseGameModeBlockedAppsChange,
	mouseGameModeAutoDetect,
	toggleMouseGameModeAutoDetect
}: MouseTriggerSubTabProps) {
	const { t } = useI18n();
	const m = t.mouse;

	return (
		<>
			<div className="setting-group">
				<SettingRow
					icon={Sparkles}
					label={m.triggerMouseButton}
					desc={m.triggerMouseButtonDesc}
				>
					<div style={{ display: "flex", gap: 6, alignItems: "center" }}>
						<ZenithSelect
							className="settings-select"
							value={mouseTriggerButton}
							onChange={(e) => handleMouseTriggerButtonChange(e.target.value)}
							disabled={recording}
							style={{ minWidth: 165 }}
						>
							<option value="middle">{m.triggers.middle}</option>
							<option value="x1">{m.triggers.x1}</option>
							<option value="x2">{m.triggers.x2}</option>
							<option value="Ctrl+middle">{m.triggers["Ctrl+middle"]}</option>
							<option value="Alt+middle">{m.triggers["Alt+middle"]}</option>
							<option value="Shift+middle">{m.triggers["Shift+middle"]}</option>
							<option value="Ctrl+right">{m.triggers["Ctrl+right"]}</option>
							<option value="Ctrl+x1">{m.triggers["Ctrl+x1"]}</option>
							<option value="Ctrl+x2">{m.triggers["Ctrl+x2"]}</option>
						</ZenithSelect>
						<button
							type="button"
							className={`settings-btn ${recording ? "primary" : ""}`}
							onClick={onRecordClick}
						>
							{recording ? m.pressButton : m.recordBtn}
						</button>
					</div>
				</SettingRow>

				<div style={{ padding: "10px 14px 4px 14px" }}>
					<span style={{ fontSize: 11, fontWeight: 600, color: "var(--zenith-text, #fff)" }}>
						{m.gestureMode}
					</span>
					<div className="rovyl-visual-grid">
						<div
							className={`rovyl-visual-card ${mouseTriggerMode === "hold" ? "active" : ""}`}
							onClick={() => handleMouseTriggerModeChange("hold")}
						>
							<div className="rovyl-visual-card-header">
								<span className="rovyl-visual-card-title">{m.holdFlickRelease}</span>
								<Hand size={15} className="rovyl-visual-card-icon" />
							</div>
							<span className="rovyl-visual-card-desc">{m.holdFlickReleaseDesc}</span>
						</div>

						<div
							className={`rovyl-visual-card ${mouseTriggerMode === "click" ? "active" : ""}`}
							onClick={() => handleMouseTriggerModeChange("click")}
						>
							<div className="rovyl-visual-card-header">
								<span className="rovyl-visual-card-title">{m.clickToToggle}</span>
								<MousePointer size={15} className="rovyl-visual-card-icon" />
							</div>
							<span className="rovyl-visual-card-desc">{m.clickToToggleDesc}</span>
						</div>
					</div>
				</div>

				<div style={{ padding: "4px 14px 4px 14px" }}>
					<span style={{ fontSize: 11, fontWeight: 600, color: "var(--zenith-text, #fff)" }}>
						{m.aimingMechanics}
					</span>
					<div className="rovyl-visual-grid">
						<div
							className={`rovyl-visual-card ${mouseSelectionMode === "area" ? "active" : ""}`}
							onClick={() => handleMouseSelectionModeChange("area")}
						>
							<div className="rovyl-visual-card-header">
								<span className="rovyl-visual-card-title">{m.directionalSector}</span>
								<Compass size={15} className="rovyl-visual-card-icon" />
							</div>
							<span className="rovyl-visual-card-desc">{m.directionalSectorDesc}</span>
						</div>

						<div
							className={`rovyl-visual-card ${mouseSelectionMode === "cursor" ? "active" : ""}`}
							onClick={() => handleMouseSelectionModeChange("cursor")}
						>
							<div className="rovyl-visual-card-header">
								<span className="rovyl-visual-card-title">{m.directTileHover}</span>
								<MousePointer size={15} className="rovyl-visual-card-icon" />
							</div>
							<span className="rovyl-visual-card-desc">{m.directTileHoverDesc}</span>
						</div>
					</div>
				</div>

				<SettingRow
					icon={Compass}
					label={m.spawnPosition}
					desc={m.spawnPositionDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={mousePlacement}
						onChange={(e) =>
							handleMousePlacementChange(e.target.value as "cursor" | "center")
						}
					>
						<option value="cursor">{m.underMousePointer}</option>
						<option value="center">{m.centerOfScreen}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={Monitor}
					label={m.targetDisplay}
					desc={m.targetDisplayDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={mouseMonitor}
						onChange={(e) =>
							handleMouseMonitorChange(e.target.value as "cursor" | "primary")
						}
					>
						<option value="cursor">{m.followMousePointer}</option>
						<option value="primary">{m.primaryMonitorOnly}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={Hash}
					label={m.quickLaunchKeys}
					desc={m.quickLaunchKeysDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={mouseNumberLaunch}
							onChange={toggleMouseNumberLaunch}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={Layers}
					label={m.workspacePeek}
					desc={m.workspacePeekDesc}
					divider={!mouseWorkspacePeek}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={mouseWorkspacePeek}
							onChange={toggleMouseWorkspacePeek}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				{mouseWorkspacePeek && (
					<>
						<SettingRow icon={Compass} label={m.peekLayout} desc={m.peekLayoutDesc}>
							<ZenithSelect
								className="settings-select"
								value={mouseWorkspacePeekStyle}
								onChange={(e) =>
									handleMouseWorkspacePeekStyleChange(e.target.value as "fan" | "ring")
								}
							>
								<option value="fan">{m.compactCard}</option>
								<option value="ring">{m.expandedList}</option>
							</ZenithSelect>
						</SettingRow>
						<SettingRow
							icon={Sliders}
							label={m.peekHoverDelay}
							desc={m.peekHoverDelayDesc(mouseWorkspacePeekDelayMs)}
							divider={false}
						>
							<input
								type="range"
								min="100"
								max="600"
								step="40"
								value={mouseWorkspacePeekDelayMs}
								onChange={(e) =>
									handleMouseWorkspacePeekDelayMsChange(parseInt(e.target.value, 10))
								}
								className="settings-slider"
							/>
						</SettingRow>
					</>
				)}
			</div>

			{/* Hands-Free Dwell Launch */}
			<div className="setting-group">
				<SettingRow
					icon={Play}
					label={m.dwellLaunch}
					desc={m.dwellLaunchDesc}
					divider={mouseInstantActivate === "dwell"}
				>
					<ZenithSelect
						className="settings-select"
						value={mouseInstantActivate}
						onChange={(e) =>
							handleMouseInstantActivateChange(e.target.value as "off" | "dwell")
						}
					>
						<option value="off">{m.dwellDisabled}</option>
						<option value="dwell">{m.dwellEnabled}</option>
					</ZenithSelect>
				</SettingRow>

				{mouseInstantActivate === "dwell" && (
					<>
						<SettingRow
							icon={Hand}
							label={m.dwellHoldTime}
							desc={m.dwellHoldTimeDesc(mouseInstantDwellMs)}
						>
							<input
								type="range"
								min="160"
								max="900"
								step="20"
								value={mouseInstantDwellMs}
								onChange={(e) =>
									handleMouseInstantDwellMsChange(parseInt(e.target.value, 10))
								}
								className="settings-slider"
							/>
						</SettingRow>

						<SettingRow
							icon={Compass}
							label={m.settleSensitivity}
							desc={m.settleSensitivityDesc}
							divider={false}
						>
							<ZenithSelect
								className="settings-select"
								value={mouseInstantSensitivity}
								onChange={(e) =>
									handleMouseInstantSensitivityChange(
										e.target.value as "low" | "medium" | "high"
									)
								}
							>
								<option value="low">{m.sensitivityLow}</option>
								<option value="medium">{m.sensitivityMedium}</option>
								<option value="high">{m.sensitivityHigh}</option>
							</ZenithSelect>
						</SettingRow>
					</>
				)}
			</div>

			{/* Fullscreen Gaming Protection */}
			<div className="setting-group">
				<SettingRow
					icon={Shield}
					label={m.gameModeProtection}
					desc={m.gameModeProtectionDesc}
					divider={!mouseGameModeEnabled}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={mouseGameModeEnabled}
							onChange={toggleMouseGameMode}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				{mouseGameModeEnabled && (
					<>
						<SettingRow
							icon={Monitor}
							label={m.protectionScope}
							desc={m.protectionScopeDesc}
						>
							<ZenithSelect
								className="settings-select"
								value={mouseGameModeScope}
								onChange={(e) =>
									handleMouseGameModeScopeChange(e.target.value as "all" | "list")
								}
							>
								<option value="all">{m.scopeAllFullscreen}</option>
								<option value="list">{m.scopeBlockedList}</option>
							</ZenithSelect>
						</SettingRow>

						{mouseGameModeScope === "list" && (
							<>
								<SettingRow
									icon={Shield}
									label={m.autoDetectGames}
									desc={m.autoDetectGamesDesc}
								>
									<label className="toggle-switch">
										<input
											type="checkbox"
											checked={mouseGameModeAutoDetect}
											onChange={toggleMouseGameModeAutoDetect}
										/>
										<span className="slider"></span>
									</label>
								</SettingRow>

								<SettingRow
									icon={Shield}
									label={m.blockedExecutables}
									desc={m.blockedExecutablesDesc}
									divider={false}
								>
									<input
										type="text"
										className="settings-text-input"
										value={mouseGameModeBlockedApps}
										onChange={(e) =>
											handleMouseGameModeBlockedAppsChange(e.target.value)
										}
										placeholder="csgo.exe, valorant.exe"
										style={{ width: 210 }}
									/>
								</SettingRow>
							</>
						)}
					</>
				)}
			</div>
		</>
	);
}
