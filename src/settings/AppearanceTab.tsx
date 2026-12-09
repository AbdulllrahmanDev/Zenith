import { Palette, Droplet, Contrast, Droplets, Sun, Square, Maximize2, PanelTop } from "lucide-react";
import { SettingRow } from "./SettingRow";
import { SettingsSlider } from "./SettingsSlider";
import { ZenithSelect } from "../components/ZenithSelect";
import { useI18n } from "../i18n";

interface AppearanceTabProps {
	themeMode: string;
	handleThemeModeChange: (mode: string) => void;
	themeColor: string;
	handleThemeColorChange: (color: string) => void;
	themeOpacity: number;
	handleOpacityChange: (val: number) => void;
	themeSaturation: number;
	handleSaturationChange: (val: number) => void;
	themeBrightness: number;
	handleBrightnessChange: (val: number) => void;
	cornersEnabled: boolean;
	toggleCorners: () => void;
	notchFloating: boolean;
	toggleNotchFloating: () => void;
	scale: number;
	handleScaleChange: (val: number) => void;
}

export function AppearanceTab({
	themeMode,
	handleThemeModeChange,
	themeColor,
	handleThemeColorChange,
	themeOpacity,
	handleOpacityChange,
	themeSaturation,
	handleSaturationChange,
	themeBrightness,
	handleBrightnessChange,
	cornersEnabled,
	toggleCorners,
	notchFloating,
	toggleNotchFloating,
	scale,
	handleScaleChange
}: AppearanceTabProps) {
	const { t } = useI18n();
	const a = t.appearance;
	const showCustomColor = themeMode === "custom";
	const showAdvancedSliders = themeMode === "custom" || themeMode === "adaptive";

	return (
		<>
			<div className="setting-group-label">{a.themeGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Palette} label={a.themeMode} desc={a.themeModeDesc}>
					<ZenithSelect
						className="settings-select"
						value={themeMode}
						onChange={(e) => handleThemeModeChange(e.target.value)}
					>
						<option value="dark">{a.themeDark}</option>
						<option value="light">{a.themeLight}</option>
						<option value="custom">{a.themeCustom}</option>
						<option value="adaptive">{a.themeAdaptive}</option>
					</ZenithSelect>
				</SettingRow>

				{showCustomColor && (
					<SettingRow
						icon={Droplet}
						label={a.customColor}
						desc={a.customColorDesc}
					>
						<div className="color-picker-row">
							<input
								type="color"
								value={themeColor}
								onChange={(e) => handleThemeColorChange(e.target.value)}
								className="color-picker-input"
							/>
							<span className="color-picker-label">{themeColor.toUpperCase()}</span>
						</div>
					</SettingRow>
				)}

				<SettingRow
					icon={Contrast}
					label={a.backgroundOpacity}
					desc={a.backgroundOpacityDesc(Math.round(themeOpacity * 100))}
					divider={showAdvancedSliders}
				>
					<SettingsSlider
						min={0.1}
						max={1.0}
						step={0.05}
						value={themeOpacity}
						onChange={handleOpacityChange}
						formatValue={(v) => `${Math.round(v * 100)}%`}
						ariaLabel={a.backgroundOpacity}
					/>
				</SettingRow>

				{showAdvancedSliders && (
					<>
						<SettingRow
							icon={Droplets}
							label={a.colorSaturation}
							desc={a.colorSaturationDesc(Math.round(themeSaturation * 100))}
						>
							<SettingsSlider
								min={0.0}
								max={1.0}
								step={0.02}
								value={themeSaturation}
								onChange={handleSaturationChange}
								formatValue={(v) => `${Math.round(v * 100)}%`}
								ariaLabel={a.colorSaturation}
							/>
						</SettingRow>

						<SettingRow
							icon={Sun}
							label={a.backgroundBrightness}
							desc={a.backgroundBrightnessDesc(Math.round(themeBrightness * 100))}
							divider={false}
						>
							<SettingsSlider
								min={0.0}
								max={1.0}
								step={0.02}
								value={themeBrightness}
								onChange={handleBrightnessChange}
								formatValue={(v) => `${Math.round(v * 100)}%`}
								ariaLabel={a.backgroundBrightness}
							/>
						</SettingRow>
					</>
				)}
			</div>

			<div className="setting-group-label">{a.displayGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Square} label={a.screenCorners} desc={a.screenCornersDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={cornersEnabled} onChange={toggleCorners} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow icon={PanelTop} label={a.floatingNotch} desc={a.floatingNotchDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={notchFloating} onChange={toggleNotchFloating} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={Maximize2}
					label={a.uiScale}
					desc={a.uiScaleDesc(Math.round(scale * 100))}
					divider={false}
				>
					<div className="scale-button-container">
						<button
							onClick={() => handleScaleChange(Math.max(0.8, parseFloat((scale - 0.1).toFixed(1))))}
							disabled={scale <= 0.8}
							className="scale-adjust-btn"
							title={a.decreaseScale}
						>
							—
						</button>
						<span className="scale-display-value">{Math.round(scale * 100)}%</span>
						<button
							onClick={() => handleScaleChange(Math.min(1.3, parseFloat((scale + 0.1).toFixed(1))))}
							disabled={scale >= 1.3}
							className="scale-adjust-btn"
							title={a.increaseScale}
						>
							+
						</button>
					</div>
				</SettingRow>
			</div>
		</>
	);
}
