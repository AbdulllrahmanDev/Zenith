import {
	AlertCircle,
	ArrowRightLeft,
	CheckCircle2,
	Cpu,
	Disc,
	Download,
	History,
	Loader2,
	Package,
	RefreshCw,
	Sliders
} from "lucide-react";
import { ConverterDonutSubTab } from "./converter/ConverterDonutSubTab";
import { ConverterGeneralSubTab } from "./converter/ConverterGeneralSubTab";
import { ConverterHistorySubTab } from "./converter/ConverterHistorySubTab";
import { ConverterPacksSubTab } from "./converter/ConverterPacksSubTab";
import type { ConverterOutputMode, ConverterSubTab, ConverterTriggerKey } from "./converter/converterHelpers";
import { useConverterTabState } from "./converter/useConverterTabState";
import "./ConverterTab.css";

export type { ConverterTriggerKey, ConverterOutputMode, ConverterSubTab };

export interface ConverterTabProps {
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
}

export function ConverterTab({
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
	converterExplorerMenu
}: ConverterTabProps) {
	const state = useConverterTabState({
		converterOutputMode,
		converterOutputFolder,
		handleConverterOutputFolderChange,
		converterExplorerMenu
	});
	const { c, dir, subTab, setSubTab } = state;

	const triggerLabel =
		converterTriggerKey === "alt"
			? c.triggerAlt
			: converterTriggerKey === "shift"
				? c.triggerShift
				: converterTriggerKey === "right-drag"
					? c.triggerRightDrag
					: c.triggerCtrl;

	const isCoreInstalling = state.coreActionRunning || Boolean(state.runtimeStatus?.installing);
	const corePct = Math.max(0, Math.min(100, Math.round((state.coreProgress?.fraction ?? 0) * 100)));
	const coreStageLabel =
		(state.coreProgress?.stage && c.runtime.stages[state.coreProgress.stage]) ||
		state.coreProgress?.message ||
		c.runtime.installingTitle;

	const renderCoreBanner = () => {
		if (isCoreInstalling) {
			return (
				<div className="zn-core-banner installing">
					<div className="zn-core-banner-top">
						<div className="zn-core-banner-info">
							<div className="zn-core-status-icon">
								<Loader2 size={15} className="zn-spin" />
							</div>
							<div className="zn-core-text">
								<div className="zn-core-title">{c.runtime.installingTitle}</div>
								<div className="zn-core-desc">{state.coreProgress?.message || coreStageLabel}</div>
							</div>
						</div>
						<span className="zn-core-pct">{corePct}%</span>
					</div>
					<div className="zn-converter-progress-track">
						<div className="zn-converter-progress-fill" style={{ width: `${corePct}%` }} />
					</div>
				</div>
			);
		}

		if (state.runtimeStatus?.core_installed) {
			return (
				<div className="zn-core-banner ready">
					<div className="zn-core-banner-top">
						<div className="zn-core-banner-info">
							<div className="zn-core-status-icon ready">
								<CheckCircle2 size={15} />
							</div>
							<div className="zn-core-text">
								<div className="zn-core-title">
									<span>{c.runtime.readyTitle}</span>
									{state.runtimeStatus.version && (
										<span className="zn-core-version-pill">v{state.runtimeStatus.version}</span>
									)}
								</div>
								<div className="zn-core-desc">{c.runtime.readyDesc(state.runtimeStatus.version)}</div>
							</div>
						</div>
					</div>
				</div>
			);
		}

		if (state.statusChecking && state.runtimeStatus === null) {
			return (
				<div className="zn-core-banner">
					<div className="zn-core-banner-top">
						<div className="zn-core-banner-info">
							<div className="zn-core-status-icon">
								<Loader2 size={15} className="zn-spin" />
							</div>
							<div className="zn-core-text">
								<div className="zn-core-title">{c.runtime.checking}</div>
							</div>
						</div>
					</div>
				</div>
			);
		}

		if (state.statusError && state.runtimeStatus === null) {
			return (
				<div className="zn-core-banner missing">
					<div className="zn-core-banner-top">
						<div className="zn-core-banner-info">
							<div className="zn-core-status-icon missing">
								<AlertCircle size={15} />
							</div>
							<div className="zn-core-text">
								<div className="zn-core-title">{c.runtime.statusCheckFailedTitle}</div>
							</div>
						</div>
						<button
							type="button"
							className="settings-btn zn-converter-primary-btn"
							onClick={state.refreshStatusAndPacks}
						>
							<RefreshCw size={13} />
							<span>{c.runtime.retryCheckButton}</span>
						</button>
					</div>
					<div className="zn-converter-error-banner" role="alert">
						<AlertCircle size={13} />
						<span>{state.statusError}</span>
					</div>
				</div>
			);
		}

		return (
			<div className="zn-core-banner missing">
				<div className="zn-core-banner-top">
					<div className="zn-core-banner-info">
						<div className="zn-core-status-icon missing">
							<Cpu size={15} />
						</div>
						<div className="zn-core-text">
							<div className="zn-core-title">{c.runtime.missingTitle}</div>
							<div className="zn-core-desc">{c.runtime.missingDesc}</div>
						</div>
					</div>
					<button
						type="button"
						className="settings-btn zn-converter-primary-btn"
						onClick={state.handleEnsureCore}
					>
						<Download size={13} />
						<span>{state.coreError ? c.runtime.retryButton : c.runtime.setupButton}</span>
					</button>
				</div>
				{state.coreError && (
					<div className="zn-converter-error-banner" role="alert">
						<AlertCircle size={13} />
						<span>{state.coreError}</span>
					</div>
				)}
			</div>
		);
	};

	return (
		<div className="zn-mouse-tab-root zn-converter-tab-root" dir={dir}>
			{/* Header Card */}
			<div className="zn-mouse-header-card">
				<div className="zn-mouse-header-left">
					<div className="zn-mouse-logo-badge">
						<ArrowRightLeft size={18} strokeWidth={1.8} />
					</div>
					<div>
						<div className="zn-mouse-header-title">
							<span>{c.headerTitle}</span>
							<span className="zn-mouse-trigger-pill">{triggerLabel}</span>
						</div>
						<div className="zn-mouse-header-sub">{c.headerSub}</div>
					</div>
				</div>

				<div className="zn-mouse-header-actions">
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={converterEnabled}
							onChange={toggleConverterEnabled}
						/>
						<span className="slider" />
					</label>
				</div>
			</div>

			{/* Core Runtime Status Banner */}
			{renderCoreBanner()}

			{/* Segmented Sub-Navigation */}
			<div className="zn-mouse-subnav" role="tablist" aria-label={c.headerTitle}>
				<button
					type="button"
					role="tab"
					aria-selected={subTab === "general"}
					className={`zn-mouse-subnav-btn ${subTab === "general" ? "active" : ""}`}
					onClick={() => setSubTab("general")}
				>
					<Sliders size={13} />
					<span>{c.subtabs.general}</span>
				</button>
				<button
					type="button"
					role="tab"
					aria-selected={subTab === "donut"}
					className={`zn-mouse-subnav-btn ${subTab === "donut" ? "active" : ""}`}
					onClick={() => setSubTab("donut")}
				>
					<Disc size={13} />
					<span>{c.subtabs.donut}</span>
				</button>
				<button
					type="button"
					role="tab"
					aria-selected={subTab === "packs"}
					className={`zn-mouse-subnav-btn ${subTab === "packs" ? "active" : ""}`}
					onClick={() => setSubTab("packs")}
				>
					<Package size={13} />
					<span>{c.subtabs.packs}</span>
				</button>
				<button
					type="button"
					role="tab"
					aria-selected={subTab === "history"}
					className={`zn-mouse-subnav-btn ${subTab === "history" ? "active" : ""}`}
					onClick={() => setSubTab("history")}
				>
					<History size={13} />
					<span>{c.subtabs.history}</span>
				</button>
			</div>

			{/* Sub-tab 1: General */}
			{subTab === "general" && (
				<ConverterGeneralSubTab
					converterEnabled={converterEnabled}
					toggleConverterEnabled={toggleConverterEnabled}
					converterTriggerKey={converterTriggerKey}
					handleConverterTriggerKeyChange={handleConverterTriggerKeyChange}
					converterBrowserDrag={converterBrowserDrag}
					toggleConverterBrowserDrag={toggleConverterBrowserDrag}
					converterOutputMode={converterOutputMode}
					handleConverterOutputModeChange={handleConverterOutputModeChange}
					converterOutputFolder={converterOutputFolder}
					handleConverterOutputFolderChange={handleConverterOutputFolderChange}
					converterExplorerMenu={converterExplorerMenu}
					explorerMenuBusy={state.explorerMenuBusy}
					explorerMenuError={state.explorerMenuError}
					onBrowseOutputFolder={state.handleBrowseOutputFolder}
					onToggleExplorerMenu={state.handleToggleExplorerMenu}
				/>
			)}

			{/* Sub-tab 2: Donut & Presets */}
			{subTab === "donut" && (
				<ConverterDonutSubTab
					converterState={state.converterState}
					stateError={state.stateError}
					profileSaveStatus={state.profileSaveStatus}
					mergedProfiles={state.mergedProfiles}
					customizedProfileIds={state.customizedProfileIds}
					activeProfile={state.activeProfile}
					selectedProfileId={state.selectedProfileId}
					setSelectedProfileId={state.setSelectedProfileId}
					addSliceSelection={state.addSliceSelection}
					extraPresets={state.customMatcherInputs.extraPresets}
					selectedPresetId={state.selectedPresetId}
					isCreatingPreset={state.isCreatingPreset}
					presetDraft={state.presetDraft}
					setPresetDraft={state.setPresetDraft}
					presetSplitMode={state.presetSplitMode}
					setPresetSplitMode={state.setPresetSplitMode}
					presetSplitInput={state.presetSplitInput}
					setPresetSplitInput={state.setPresetSplitInput}
					presetError={state.presetError}
					presetSavedFlash={state.presetSavedFlash}
					onMoveSlice={state.handleMoveSlice}
					onRemoveSlice={state.handleRemoveSlice}
					onAddSlice={state.handleAddSlice}
					onResetCategoryProfile={state.handleResetCategoryProfile}
					onResetAllProfiles={state.handleResetAllProfiles}
					onSelectPresetForEdit={state.handleSelectPresetForEdit}
					onNewPreset={state.handleNewPreset}
					onSavePreset={state.handleSavePreset}
					onDeleteOrResetPreset={state.handleDeleteOrResetPreset}
					onAddPresetToFace={state.handleAddPresetToFace}
				/>
			)}

			{/* Sub-tab 3: Packs */}
			{subTab === "packs" && (
				<ConverterPacksSubTab
					runtimeStatus={state.runtimeStatus}
					coreActionRunning={state.coreActionRunning}
					engines={state.engines}
					enginesLoading={state.enginesLoading}
					enginesError={state.enginesError}
					activeEngineOp={state.activeEngineOp}
					engineProgress={state.engineProgress}
					packErrors={state.packErrors}
					onRefresh={state.refreshStatusAndPacks}
					onInstallPack={state.handleInstallPack}
					onRemovePack={state.handleRemovePack}
				/>
			)}

			{/* Sub-tab 4: Watch & History */}
			{subTab === "history" && (
				<ConverterHistorySubTab
					converterState={state.converterState}
					stateError={state.stateError}
					historyError={state.historyError}
					clearingHistory={state.clearingHistory}
					queuedFiles={state.queuedFiles}
					setQueuedFiles={state.setQueuedFiles}
					isDropOver={state.isDropOver}
					setIsDropOver={state.setIsDropOver}
					dropJob={state.dropJob}
					setDropJob={state.setDropJob}
					pendingDropInstall={state.pendingDropInstall}
					setPendingDropInstall={state.setPendingDropInstall}
					dropZoneDonutSides={state.dropZoneDonutSides}
					presetsById={state.customMatcherInputs.presetsById}
					watchStatuses={state.watchStatuses}
					watchSaving={state.watchSaving}
					watchError={state.watchError}
					setWatchError={state.setWatchError}
					watchEditorOpen={state.watchEditorOpen}
					setWatchEditorOpen={state.setWatchEditorOpen}
					setWatchEditingId={state.setWatchEditingId}
					watchDraft={state.watchDraft}
					setWatchDraft={state.setWatchDraft}
					watchTargetMode={state.watchTargetMode}
					setWatchTargetMode={state.setWatchTargetMode}
					watchCustomFormat={state.watchCustomFormat}
					setWatchCustomFormat={state.setWatchCustomFormat}
					watchTargetGroups={state.watchTargetGroups}
					onBrowseDropZoneFiles={state.handleBrowseDropZoneFiles}
					onDropTargetClick={state.handleDropTargetClick}
					onConfirmDropInstall={state.handleConfirmDropInstall}
					onCancelActiveDropJob={state.cancelActiveDropJobIfRunning}
					onCancelDropJob={state.handleCancelDropJob}
					onOpenOutput={state.handleOpenOutput}
					onClearHistory={state.handleClearHistory}
					onOpenNewWatchForm={state.handleOpenNewWatchForm}
					onEditWatchRule={state.handleEditWatchRule}
					onBrowseWatchFolder={state.handleBrowseWatchFolder}
					onSaveWatchDraft={state.handleSaveWatchDraft}
					onToggleWatchRule={state.handleToggleWatchRule}
					onDeleteWatchRule={state.handleDeleteWatchRule}
				/>
			)}
		</div>
	);
}
