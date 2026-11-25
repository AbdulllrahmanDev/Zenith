import { Eye, Hash, Layers, Tag } from "lucide-react";
import { SettingRow } from "../SettingRow";
import { useI18n } from "../../i18n";
import {
	HOVER_COLOR_PRESETS,
	type RadialWheelConfig,
	type RadialWorkspace
} from "../../radial/types";
import { WheelPreview } from "../../radial/WheelPreview";

export interface MouseAppearanceSubTabProps {
	currentWs: RadialWorkspace;
	wheelConfig: Partial<RadialWheelConfig>;
	mouseAreaWedges: boolean;
	toggleMouseAreaWedges: () => void;
	mouseHoverColor: string;
	handleMouseHoverColorChange: (val: string) => void;
	mouseMenuRadius: number;
	handleMouseMenuRadiusChange: (val: number) => void;
	mouseIconSize: number;
	handleMouseIconSizeChange: (val: number) => void;
	mouseAppSpacing: number;
	handleMouseAppSpacingChange: (val: number) => void;
	mouseActivationThreshold: number;
	handleMouseActivationThresholdChange: (val: number) => void;
	mouseBackdropOpacity: number;
	handleMouseBackdropOpacityChange: (val: number) => void;
	mouseShowLabels: boolean;
	toggleMouseShowLabels: () => void;
	mouseAlwaysShowLabels: boolean;
	toggleMouseAlwaysShowLabels: () => void;
	mouseNumberLabels: boolean;
	toggleMouseNumberLabels: () => void;
	mouseShowWorkspacePill: boolean;
	toggleMouseShowWorkspacePill: () => void;
}

export function MouseAppearanceSubTab({
	currentWs,
	wheelConfig,
	mouseAreaWedges,
	toggleMouseAreaWedges,
	mouseHoverColor,
	handleMouseHoverColorChange,
	mouseMenuRadius,
	handleMouseMenuRadiusChange,
	mouseIconSize,
	handleMouseIconSizeChange,
	mouseAppSpacing,
	handleMouseAppSpacingChange,
	mouseActivationThreshold,
	handleMouseActivationThresholdChange,
	mouseBackdropOpacity,
	handleMouseBackdropOpacityChange,
	mouseShowLabels,
	toggleMouseShowLabels,
	mouseAlwaysShowLabels,
	toggleMouseAlwaysShowLabels,
	mouseNumberLabels,
	toggleMouseNumberLabels,
	mouseShowWorkspacePill,
	toggleMouseShowWorkspacePill
}: MouseAppearanceSubTabProps) {
	const { t } = useI18n();
	const m = t.mouse;

	return (
		<div className="setting-group">
			<div className="zn-appearance-split">
				<div className="zn-appearance-preview-sticky">
					<WheelPreview
						items={currentWs.items}
						config={wheelConfig}
						areaWedges={mouseAreaWedges}
						workspaceName={currentWs.name}
						size={236}
					/>
				</div>

				<div className="zn-appearance-controls">
					{/* Hover Accent Swatches */}
					<div className="zn-control-block">
						<div className="zn-control-block-header">
							<span>{m.hoverHighlightColor}</span>
							<span className="zn-control-val">{mouseHoverColor.toUpperCase()}</span>
						</div>
						<div className="zn-color-swatch-row">
							{HOVER_COLOR_PRESETS.map((preset) => (
								<button
									key={preset.value}
									type="button"
									title={
										m.hoverColors[preset.value as keyof typeof m.hoverColors] ?? preset.label
									}
									className={`zn-color-swatch ${
										mouseHoverColor.toLowerCase() === preset.value.toLowerCase()
											? "active"
											: ""
									}`}
									style={{ background: preset.value }}
									onClick={() => handleMouseHoverColorChange(preset.value)}
								/>
							))}
							<label className="zn-color-custom-picker" title={m.customHexTitle}>
								<input
									type="color"
									value={mouseHoverColor}
									onChange={(e) => handleMouseHoverColorChange(e.target.value)}
								/>
								<span>{t.common.custom}</span>
							</label>
						</div>
					</div>

					{/* Geometry Sliders in Responsive Grid */}
					<div className="zn-controls-grid-2">
						<div className="zn-control-block">
							<div className="zn-control-block-header">
								<span>{m.wheelRadius}</span>
								<span className="zn-control-val">{mouseMenuRadius} px</span>
							</div>
							<input
								type="range"
								min="80"
								max="210"
								step="1"
								value={mouseMenuRadius}
								onChange={(e) => handleMouseMenuRadiusChange(parseInt(e.target.value, 10))}
								className="settings-slider"
								style={{ width: "100%" }}
							/>
						</div>

						<div className="zn-control-block">
							<div className="zn-control-block-header">
								<span>{m.tileSize}</span>
								<span className="zn-control-val">{mouseIconSize} px</span>
							</div>
							<input
								type="range"
								min="40"
								max="76"
								step="1"
								value={mouseIconSize}
								onChange={(e) => handleMouseIconSizeChange(parseInt(e.target.value, 10))}
								className="settings-slider"
								style={{ width: "100%" }}
							/>
						</div>

						<div className="zn-control-block">
							<div className="zn-control-block-header">
								<span>{m.tileSpacing}</span>
								<span className="zn-control-val">{mouseAppSpacing} px</span>
							</div>
							<input
								type="range"
								min="4"
								max="28"
								step="1"
								value={mouseAppSpacing}
								onChange={(e) => handleMouseAppSpacingChange(parseInt(e.target.value, 10))}
								className="settings-slider"
								style={{ width: "100%" }}
							/>
						</div>

						<div className="zn-control-block">
							<div className="zn-control-block-header">
								<span>{m.centerDeadZone}</span>
								<span className="zn-control-val">{mouseActivationThreshold} px</span>
							</div>
							<input
								type="range"
								min="36"
								max="96"
								step="1"
								value={mouseActivationThreshold}
								onChange={(e) =>
									handleMouseActivationThresholdChange(parseInt(e.target.value, 10))
								}
								className="settings-slider"
								style={{ width: "100%" }}
							/>
						</div>

						<div className="zn-control-block" style={{ gridColumn: "1 / -1" }}>
							<div className="zn-control-block-header">
								<span>{m.scrimBackdropDarkness}</span>
								<span className="zn-control-val">{Math.round(mouseBackdropOpacity * 100)}%</span>
							</div>
							<input
								type="range"
								min="0"
								max="1"
								step="0.01"
								value={mouseBackdropOpacity}
								onChange={(e) =>
									handleMouseBackdropOpacityChange(parseFloat(e.target.value))
								}
								className="settings-slider"
								style={{ width: "100%" }}
							/>
						</div>
					</div>
				</div>
			</div>

			<SettingRow
				icon={Layers}
				label={m.radialSectorWedges}
				desc={m.radialSectorWedgesDesc}
			>
				<label className="toggle-switch">
					<input
						type="checkbox"
						checked={mouseAreaWedges}
						onChange={toggleMouseAreaWedges}
					/>
					<span className="slider"></span>
				</label>
			</SettingRow>

			<SettingRow
				icon={Tag}
				label={m.showShortcutLabels}
				desc={m.showShortcutLabelsDesc}
			>
				<label className="toggle-switch">
					<input
						type="checkbox"
						checked={mouseShowLabels}
						onChange={toggleMouseShowLabels}
					/>
					<span className="slider"></span>
				</label>
			</SettingRow>

			{mouseShowLabels && (
				<SettingRow
					icon={Eye}
					label={m.alwaysShowAllLabels}
					desc={m.alwaysShowAllLabelsDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={mouseAlwaysShowLabels}
							onChange={toggleMouseAlwaysShowLabels}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>
			)}

			<SettingRow
				icon={Hash}
				label={m.numberBadges}
				desc={m.numberBadgesDesc}
			>
				<label className="toggle-switch">
					<input
						type="checkbox"
						checked={mouseNumberLabels}
						onChange={toggleMouseNumberLabels}
					/>
					<span className="slider"></span>
				</label>
			</SettingRow>

			<SettingRow
				icon={Layers}
				label={m.workspaceSwitcherPill}
				desc={m.workspaceSwitcherPillDesc}
				divider={false}
			>
				<label className="toggle-switch">
					<input
						type="checkbox"
						checked={mouseShowWorkspacePill}
						onChange={toggleMouseShowWorkspacePill}
					/>
					<span className="slider"></span>
				</label>
			</SettingRow>
		</div>
	);
}
