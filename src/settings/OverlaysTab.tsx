import { Volume2, Sun, ArrowLeftToLine, ArrowRightToLine, Keyboard, Mic, Moon, AlertTriangle, Shield, ArrowLeftRight } from "lucide-react";
import { SettingRow } from "./SettingRow";
import { ZenithSelect } from "../components/ZenithSelect";
import { useI18n } from "../i18n";

type OverlaySide = "left" | "right";

function SideSelector({
	value,
	onChange,
	leftLabel,
	rightLabel
}: {
	value: OverlaySide;
	onChange: (side: OverlaySide) => void;
	leftLabel: string;
	rightLabel: string;
}) {
	return (
		<div
			style={{
				display: "inline-flex",
				alignItems: "center",
				gap: "2px",
				padding: "2px",
				borderRadius: "8px",
				background: "rgba(255, 255, 255, 0.06)",
				border: "1px solid rgba(255, 255, 255, 0.09)",
				marginInlineEnd: "10px"
			}}
		>
			{(["left", "right"] as const).map((side) => {
				const active = value === side;
				return (
					<button
						key={side}
						type="button"
						onClick={() => onChange(side)}
						style={{
							border: "none",
							borderRadius: "6px",
							padding: "3px 8px",
							fontSize: "11px",
							fontWeight: active ? 600 : 500,
							cursor: "pointer",
							background: active ? "var(--zenith-accent, rgba(255, 255, 255, 0.2))" : "transparent",
							color: active ? "#fff" : "var(--text-secondary, rgba(255, 255, 255, 0.65))",
							transition: "background 0.15s ease, color 0.15s ease"
						}}
					>
						{side === "left" ? leftLabel : rightLabel}
					</button>
				);
			})}
		</div>
	);
}

interface OverlaysTabProps {
	dockEnabled: boolean;
	dockPosition: "bottom" | "left" | "right";
	overlaysWorkMode: boolean;
	toggleOverlaysWorkMode: () => void;
	overlaysCycleKey: "alt" | "tab" | "shift" | "space" | "off";
	setOverlaysCycleKey: (val: "alt" | "tab" | "shift" | "space" | "off") => void;
	volumeOverlaySide: OverlaySide;
	setVolumeOverlaySide: (side: OverlaySide) => void;
	brightnessOverlaySide: OverlaySide;
	setBrightnessOverlaySide: (side: OverlaySide) => void;
	micOverlaySide: OverlaySide;
	setMicOverlaySide: (side: OverlaySide) => void;
	warmthOverlaySide: OverlaySide;
	setWarmthOverlaySide: (side: OverlaySide) => void;
	keyboardOverlaySide: OverlaySide;
	setKeyboardOverlaySide: (side: OverlaySide) => void;
	volumeOverlayEnabled: boolean;
	toggleVolumeOverlay: () => void;
	volumeEdgeEnabled: boolean;
	toggleVolumeEdge: () => void;
	brightnessOverlayEnabled: boolean;
	toggleBrightnessOverlay: () => void;
	brightnessEdgeEnabled: boolean;
	toggleBrightnessEdge: () => void;
	keyboardOverlayEnabled: boolean;
	toggleKeyboardOverlay: () => void;
	micOverlayEnabled: boolean;
	toggleMicOverlay: () => void;
	warmthOverlayEnabled: boolean;
	toggleWarmthOverlay: () => void;
}

export function OverlaysTab({
	dockEnabled,
	dockPosition,
	overlaysWorkMode,
	toggleOverlaysWorkMode,
	overlaysCycleKey,
	setOverlaysCycleKey,
	volumeOverlaySide,
	setVolumeOverlaySide,
	brightnessOverlaySide,
	setBrightnessOverlaySide,
	micOverlaySide,
	setMicOverlaySide,
	warmthOverlaySide,
	setWarmthOverlaySide,
	keyboardOverlaySide,
	setKeyboardOverlaySide,
	volumeOverlayEnabled,
	toggleVolumeOverlay,
	volumeEdgeEnabled,
	toggleVolumeEdge,
	brightnessOverlayEnabled,
	toggleBrightnessOverlay,
	brightnessEdgeEnabled,
	toggleBrightnessEdge,
	keyboardOverlayEnabled,
	toggleKeyboardOverlay,
	micOverlayEnabled,
	toggleMicOverlay,
	warmthOverlayEnabled,
	toggleWarmthOverlay
}: OverlaysTabProps) {
	const { t } = useI18n();
	const ov = t.overlays;

	return (
		<>
			<div className="setting-group-label">{ov.group}</div>
			{dockEnabled && (dockPosition === "left" || dockPosition === "right") && (
				<div
					style={{
						display: "flex",
						alignItems: "center",
						gap: "8px",
						marginBottom: "12px",
						padding: "10px 12px",
						borderRadius: "10px",
						background: "rgba(245, 158, 11, 0.12)",
						border: "1px solid rgba(245, 158, 11, 0.28)",
						color: "rgba(253, 230, 138, 0.95)",
						fontSize: "12px",
						lineHeight: 1.5
					}}
				>
					<AlertTriangle size={14} style={{ flexShrink: 0 }} />
					<span>{dockPosition === "left" ? ov.dockConflictLeft : ov.dockConflictRight}</span>
				</div>
			)}
			<div className="setting-group">
				<SettingRow icon={Shield} label={ov.workMode} desc={ov.workModeDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={overlaysWorkMode} onChange={toggleOverlaysWorkMode} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow icon={ArrowLeftRight} label={ov.cycleKey} desc={ov.cycleKeyDesc}>
					<ZenithSelect
						className="settings-select"
						value={overlaysCycleKey}
						onChange={(e) =>
							setOverlaysCycleKey(e.target.value as "alt" | "tab" | "shift" | "space" | "off")
						}
					>
						<option value="alt">Alt</option>
						<option value="tab">Tab</option>
						<option value="shift">Shift</option>
						<option value="space">Space</option>
						<option value="off">{ov.cycleKeyOff}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow icon={Volume2} label={ov.volumeHud} desc={ov.volumeHudDesc}>
					{volumeOverlayEnabled && (
						<SideSelector
							value={volumeOverlaySide}
							onChange={setVolumeOverlaySide}
							leftLabel={ov.sideLeft}
							rightLabel={ov.sideRight}
						/>
					)}
					<label className="toggle-switch">
						<input type="checkbox" checked={volumeOverlayEnabled} onChange={toggleVolumeOverlay} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{volumeOverlayEnabled && (
					<SettingRow
						icon={ArrowLeftToLine}
						label={ov.showOnEdgeHover}
						desc={ov.volumeEdgeDesc}
					>
						<label className="toggle-switch">
							<input type="checkbox" checked={volumeEdgeEnabled} onChange={toggleVolumeEdge} />
							<span className="slider"></span>
						</label>
					</SettingRow>
				)}

				<SettingRow icon={Sun} label={ov.brightnessHud} desc={ov.brightnessHudDesc}>
					{brightnessOverlayEnabled && (
						<SideSelector
							value={brightnessOverlaySide}
							onChange={setBrightnessOverlaySide}
							leftLabel={ov.sideLeft}
							rightLabel={ov.sideRight}
						/>
					)}
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={brightnessOverlayEnabled}
							onChange={toggleBrightnessOverlay}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				{brightnessOverlayEnabled && (
					<SettingRow
						icon={ArrowRightToLine}
						label={ov.showOnEdgeHover}
						desc={ov.brightnessEdgeDesc}
					>
						<label className="toggle-switch">
							<input
								type="checkbox"
								checked={brightnessEdgeEnabled}
								onChange={toggleBrightnessEdge}
							/>
							<span className="slider"></span>
						</label>
					</SettingRow>
				)}

				<SettingRow icon={Keyboard} label={ov.keyboardHud} desc={ov.keyboardHudDesc}>
					{keyboardOverlayEnabled && (
						<SideSelector
							value={keyboardOverlaySide}
							onChange={setKeyboardOverlaySide}
							leftLabel={ov.sideLeft}
							rightLabel={ov.sideRight}
						/>
					)}
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={keyboardOverlayEnabled}
							onChange={toggleKeyboardOverlay}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow icon={Mic} label={ov.micHud} desc={ov.micHudDesc}>
					{micOverlayEnabled && (
						<SideSelector
							value={micOverlaySide}
							onChange={setMicOverlaySide}
							leftLabel={ov.sideLeft}
							rightLabel={ov.sideRight}
						/>
					)}
					<label className="toggle-switch">
						<input type="checkbox" checked={micOverlayEnabled} onChange={toggleMicOverlay} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow icon={Moon} label={ov.warmthHud} desc={ov.warmthHudDesc} divider={false}>
					{warmthOverlayEnabled && (
						<SideSelector
							value={warmthOverlaySide}
							onChange={setWarmthOverlaySide}
							leftLabel={ov.sideLeft}
							rightLabel={ov.sideRight}
						/>
					)}
					<label className="toggle-switch">
						<input type="checkbox" checked={warmthOverlayEnabled} onChange={toggleWarmthOverlay} />
						<span className="slider"></span>
					</label>
				</SettingRow>
			</div>
		</>
	);
}
