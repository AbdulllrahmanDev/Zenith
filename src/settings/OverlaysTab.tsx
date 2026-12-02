import { Volume2, Sun, ArrowLeftToLine, ArrowRightToLine, Keyboard, Mic, Moon } from "lucide-react";
import { SettingRow } from "./SettingRow";
import { useI18n } from "../i18n";

interface OverlaysTabProps {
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
			<div className="setting-group">
				<SettingRow icon={Volume2} label={ov.volumeHud} desc={ov.volumeHudDesc}>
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
					<label className="toggle-switch">
						<input type="checkbox" checked={micOverlayEnabled} onChange={toggleMicOverlay} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow icon={Moon} label={ov.warmthHud} desc={ov.warmthHudDesc} divider={false}>
					<label className="toggle-switch">
						<input type="checkbox" checked={warmthOverlayEnabled} onChange={toggleWarmthOverlay} />
						<span className="slider"></span>
					</label>
				</SettingRow>
			</div>
		</>
	);
}
