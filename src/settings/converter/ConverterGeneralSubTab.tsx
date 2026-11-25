import { AlertCircle, Folder, FolderOpen, Globe, Keyboard, Menu, Power } from "lucide-react";
import { SettingRow } from "../SettingRow";
import { ZenithSelect } from "../../components/ZenithSelect";
import { useI18n } from "../../i18n";
import type { ConverterOutputMode, ConverterTriggerKey } from "./converterHelpers";

export interface ConverterGeneralSubTabProps {
	converterEnabled: boolean;
	toggleConverterEnabled: () => void;
	converterTriggerKey: ConverterTriggerKey;
	handleConverterTriggerKeyChange: (v: ConverterTriggerKey) => void;
	converterBrowserDrag: boolean;
	toggleConverterBrowserDrag: () => void;
	converterOutputMode: ConverterOutputMode;
	handleConverterOutputModeChange: (v: ConverterOutputMode) => void;
	converterOutputFolder: string;
	handleConverterOutputFolderChange: (v: string) => void;
	converterExplorerMenu: boolean;
	explorerMenuBusy: boolean;
	explorerMenuError: string | null;
	onBrowseOutputFolder: () => void;
	onToggleExplorerMenu: () => void;
}

export function ConverterGeneralSubTab({
	converterEnabled,
	toggleConverterEnabled,
	converterTriggerKey,
	handleConverterTriggerKeyChange,
	converterBrowserDrag,
	toggleConverterBrowserDrag,
	converterOutputMode,
	handleConverterOutputModeChange,
	converterOutputFolder,
	handleConverterOutputFolderChange,
	converterExplorerMenu,
	explorerMenuBusy,
	explorerMenuError,
	onBrowseOutputFolder,
	onToggleExplorerMenu
}: ConverterGeneralSubTabProps) {
	const { t } = useI18n();
	const c = t.converter;

	return (
		<div key="general" className="zn-converter-panel">
			<div className="setting-group-label">{c.triggerGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Power}
					label={c.enableConverter}
					desc={c.enableConverterDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={converterEnabled}
							onChange={toggleConverterEnabled}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				<SettingRow
					icon={Keyboard}
					label={c.triggerKey}
					desc={c.triggerKeyDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={converterTriggerKey}
						onChange={(e) =>
							handleConverterTriggerKeyChange(e.target.value as ConverterTriggerKey)
						}
					>
						<option value="ctrl">{c.triggerCtrl}</option>
						<option value="alt">{c.triggerAlt}</option>
						<option value="shift">{c.triggerShift}</option>
						<option value="right-drag">{c.triggerRightDrag}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={Globe}
					label={c.browserDrag}
					desc={c.browserDragDesc}
					divider={false}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={converterBrowserDrag}
							onChange={toggleConverterBrowserDrag}
						/>
						<span className="slider" />
					</label>
				</SettingRow>
			</div>

			<div className="setting-group-label">{c.outputGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Folder}
					label={c.outputMode}
					desc={c.outputModeDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={converterOutputMode}
						onChange={(e) =>
							handleConverterOutputModeChange(e.target.value as ConverterOutputMode)
						}
					>
						<option value="next-to-source">{c.outputNextToSource}</option>
						<option value="folder">{c.outputFolder}</option>
					</ZenithSelect>
				</SettingRow>

				{converterOutputMode === "folder" && (
					<SettingRow
						icon={FolderOpen}
						label={c.outputFolderPath}
						desc={c.outputFolderPathDesc}
					>
						<div className="zn-converter-folder-control">
							<input
								type="text"
								className="settings-text-input zn-converter-folder-input"
								value={converterOutputFolder}
								placeholder={c.outputFolderPlaceholder}
								onChange={(e) => handleConverterOutputFolderChange(e.target.value)}
							/>
							<button
								type="button"
								className="settings-btn"
								onClick={onBrowseOutputFolder}
							>
								{t.common.browseDots}
							</button>
						</div>
					</SettingRow>
				)}

				<SettingRow
					icon={Menu}
					label={c.explorerMenu}
					desc={c.explorerMenuDesc}
					divider={false}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={converterExplorerMenu}
							disabled={explorerMenuBusy}
							onChange={onToggleExplorerMenu}
						/>
						<span className="slider" />
					</label>
				</SettingRow>
				{explorerMenuError && (
					<div className="zn-converter-error-banner zn-explorer-menu-error" role="alert">
						<AlertCircle size={13} />
						<span>{explorerMenuError}</span>
					</div>
				)}
			</div>
		</div>
	);
}
